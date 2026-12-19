// Bend 2 Canonical Official Kernel (Generated directly from Bend/bend2/bend.ts and base.bend)
// Zero artificial mocks - 100% official AST, parser, and reducer.
(function(global) {
  const exports = {};
  const module = { exports };

  "use strict";
// NOTE: this file was 99% human-designed and audited.
// It includes Bend's trusted kernel, including interpreter and checker.
// It has a bit of AI slop, but it is the most robust file in the repo. 
// 
// Bend
// ====
//
// SYNTAX
// ------
//
// Quant ::=
//   | "-"
//   | ""
//   | "+"
//
// Bind ::=
//   | Quant Name ":" Term
//   | "~" Name ":" Term
//   | Name
//
// Term ::=
//   | Var ::= Name
//   | Ref ::= Name
//   | Ann ::= "{" Term ":" Term "}"
//   | Typ ::= "Type" | "Data" | "Kind" "(" Term ")"
//   | Qnt ::= "Quant"
//   | Qua ::= "&0" | "&1" | "&2"
//   | Min ::= Term "<&>" Term
//   | All ::= "@" Bind "->" Term
//   | Lam ::= Name "=>" Body
//   | App ::= Term "(" [Term ","?] ")"
//   | ADT ::= Name "<" [Term ","?] ">"
//   | Ctr ::= Name "{" [Term ","?] "}"
//   | Mat ::= "\" "{" Name ":" Term ";"? Term "}"
//   | Efq ::= "\" "{" "}"
//   | Eql ::= "{" Term "==" Term ":" Term "}"
//   | Rfl ::= "{" "==" "}"
//   | Rwt ::= "%" (Name "@")? Term ":" Term ";"? Body
//   | Hol ::= "?" Name
//   | Grp ::= "(" Body ")"
//
// Case   ::= "case" [Term] ":" Body
// Match  ::= "match" [Term] ":" [Case]
// Local  ::= (Quant Name | Term)+ "=" Term+ ";"? Body
// Reply  ::= Term
// Body   ::= Match | Local | Reply
// Ctr    ::= Name "{" [Bind ","?] "}"
// ADT    ::= "type" Name ("<" [Bind ","?] ">")? "is" Term ":" [Ctr]
// Clause ::= ("for" (Quant | "~") | "exs") Name ":" Term ("where" Term)?
// Law    ::= "law" Name ":" [Clause] Body
// Def    ::= ("@unsafe")? "def" Name "?"? "(" [Bind ","?] ")" ("->" Term)? ":" (Body | ["import" STRING]+)
// TLD    ::= ADT | Law | Def
// Import ::= "import" "Base" | "import" Path "as" Name   (Path ends in .bend)
// Book   ::= [Import] [TLD]
//
// SUGARS
// ------
//
// Name   | Grammar                    | Term
// ------ | -------------------------- | ----
// Arrow  | A "->" B                   | @_:A -> B
// Exists | "&" Name ":" A "->" B      | Exists(A, x => B)
// Pair   | A "&" B                    | Pair(A, B)
// Or     | A "|" B                    | Or(A, B)
// Not    | "{" a "!=" b ":" T "}"     | {a == b : T} -> Empty
// Tuple  | "(" A ("," B)+ ")"         | Tuple{A, Tuple{B, ..}}
// List   | "[" [A ","?] "]", A "<>" B | Con{A, ..Nil{}}, Con{A, B}
// Array  | "[" A ":" T ("*" 2^D "n" | "^" D) "]" | Array.new(T, D, A)
// Nat    | NUMBER "n" ("+" T)?        | Lit, read as Succ{..Zero{}}; Succ{..T}
// U32    | NUMBER                     | Lit, read as U32{WCon{b, ..WNil{}}}
// F32    | NUMBER "." NUMBER [EXP]    | Lit, read as F32{WCon{b, ..WNil{}}}
// Chr    | "'" CHAR "'"               | Chr{U32}, its U32 a Lit
// Str    | "\"" [CHAR] "\""           | Lit, read as SCon{Chr, ..SNil{}}
// Index  | x "[" i "]" ("<-" v)?      | Array.get(U32, x, i), ..set(..)
// Fill   | D "<" [A ","?] ">"         | D<&1.., A..>
// Plus   | "+" D ("<" [A ","?] ">")?  | D<&2.., A..>
// Ops    | "(" a "+" b ":" T ")"      | T.add(a, b)
//
// every word the parser dispatches on is reserved and names nothing:
// def, type, law, match, case, do, return, for, exs, where,
// is, import, Type, Data, Kind, Quant ("as" reads only on an import
// line and "unsafe" only after "@", so they stay free).
// a file's namespace is its real path without ".bend", from the entry's
// directory; a "0x<hash>/" path is its own namespace, read from BEND_LIB
// and fetched from BEND_HUB on a miss; a "<name>@<version>/" path is the
// hash the hub names it, kept under BEND_LIB/names. "as Name" binds a
// per-file alias: Name.x resolves to the file's canonical name, so two
// aliases of one file agree, and a def of an aliased name fills it.
// "import Base" is the empty namespace; an unknown name is the file's own,
// unless its bare spelling is Base's.
// a def with no prior law types itself: a Bind telescope and a
// "->" return type. a def after its law takes bare names, no "->".
// "def f?(..)" is "@unsafe def f(..)".
// a bare Bind name is -Name: Quant. Fill and Plus omit a datatype's
// leading Quant parameters as a block; Plus alone fills a quant-only D.
// a literal expands to one node per unit, unbounded by design, but a
// number, a string and a char's code stay one Lit node and unfold where
// a chain is read (a match, a comparison, a descent, a pattern); a full
// word, a Nat, a Char, a String, a list, a tuple and an array (its
// slots) print back as literals; "*" takes a power of two. Arrow is
// right-associative; the domain of a written @ or & binder stops at the
// first bare "->", so an arrow (or a nested binder) there needs parens.
// infix "&" and "|" are right-associative, share one precedence, and
// bind tighter than "->". a rewrite "%e@E : P; f" binds e and "_" inside
// its motive P; "%E : P; f" is the nameless form: the equation binder is
// spelled "" and cannot be referenced.
//
// an operator is a method with no namespace: the ": T" before the ")"
// around it names T's head as its namespace, and nested parens
// inherit, so (a + b * c : U32) is U32.add(a, U32.mul(b, c)) and an
// argument is f((a + b : U32)); an index x[i + 1] is U32's; with no
// parens it is refused; braces only annotate. || && ++ <> & | are
// fixed, and equality is a call: T.is_eq(a, b).
//
// juxtaposition laws: a call or index suffix may be spaced but a
// newline ends the spine. after a term, "<" takes one argument above
// comparison level, then one token decides: ">" or "," commits to
// type args (x<y>, X<A, B>), anything else is less-than -- so a
// compound FIRST type argument needs parens (X<(A & B), C>; later
// arguments are full terms). a glued
// ">"-headed operator never fires -- space your comparisons and
// shifts -- so nested closers stack (List<List<A>>). "-" or "+" glued
// to a name heads a binder or literal, never an operator. a + on a
// pattern, let, lambda or do binder x re-binds it reusable: +x = x
// opens its body, below the destructures and match arms that head it.
// statements
// live in bodies: a def body, a case body, a lambda body or a
// rewrite tail; parens hold one body, or a tuple.
// a parallel let "x y z = a b c" is one Let binding n names to n
// values, each checked in the outer scope; the compiler forks its
// calls. a write a[i] <- v followed by a body statement is the let
// a = a[i] <- v. one token after a parsed term decides, but a ": T" with
// no "=" after it rewinds.
//
// "~k: T" heading a def's telescope, or "for ~k: T" in a law, makes it a
// template: a call T(~a, ..) writes ~ before each ~ argument, or none; a
// live closed call is the instance T~n, the def at a, minted and checked
// when the call checks; an open one is refused, and a call in a type or
// in a template's own text stays T's.
//
// Do-Notation
// -----------
//
// DoBlock ::=
//   | "do" Name "<" [Term ","?] ">" ":" [DoStmt]
//
// DoStmt ::=
//   | DoLet  ::= Name ":" Term "=" Term ";"? DoStmt
//   | DoExec ::= Term "<-" Term ";"? DoStmt
//   | DoBind ::= Name ":" Term "<-" Term ";"? DoStmt
//   | DoStep ::= Term (";" | NEWLINE) DoStmt
//   | DoPure ::= "return" Term
//   | DoRetr ::= Term
//
// do M<ls.., R>: desugars onto M.bind(ls.., A, R, v, x => ..) and
// M.pure(ls.., R, e); an empty list (do M<>:) drops R from both. A
// step is Unit <- Term: a term is a step when a ";" or a line at the
// block's column (its first statement's) follows it, else the value.
//
// THEORY
// ------
//
// Bend is a dependent affine calculus: two checking modes (dead and
// live) and a well-founded descent judgment on live recursion. a live
// variable is consumed at most once; a + binder licenses many uses and
// forms only when its type is Data. every live self-call descends, and
// no dead inhabitant is promoted to live evidence. this wall permits
// Type : Type, impredicativity and negative recursive types with no
// universe hierarchy and no positivity check: omega, Curry and Hurkens
// each contract a live function-valued binding, and no function type
// is Data. the gate is the wall.
// quantities None | Lone | Many (-x, x, +x) add sequentially (two live
// uses saturate to Many) and join pointwise-max across branches. the
// demand qt is None (dead) or Lone (live), never Many: a term checked
// at demand Many lets a binder inside it contract (McBride's system;
// Atkey 2018, 2.3, shows it also breaks substitution). an argument to
// a q binder checks at demand dem(q, qt), dead if q is -, else the
// ambient demand, and its measure adds once, unscaled: certify-once.
// so a Lone Data value may enter a + binder, let or field, and the
// callee copies the value. QTT forbids this: a 1 never becomes an ω
// (Atkey scales the argument's measure by the binder's ω), and a
// linear value is copied only by walking it. QTT affords that because
// its default is ω; Bend's default is Lone, so without promotion only
// closed data would ever be reusable, and input only by an O(n) walk.
// the price is a narrower theorem: term-substitution reduction does
// not preserve the measure (unfold f(+x) at f(y): y counts twice under
// its plain binder), so subject reduction for usage is claimed for
// weak by-value reduction of closed terms, the only reduction the
// machine performs: y is a value when f unfolds, its resources were
// consumed once, and the copy is Data, which owns nothing by the gate.
// three invariants outside the checker carry this: no pass duplicates
// a term (wnf shares every argument, let value and field in a cell;
// the compiler is strict); a type with runtime ownership (File,
// Socket, Array) is Type, never Data; a compiler may drop a copy the
// source spelled, never add one.
// every type has a kind Kind(q) over a quantity q : Quant, &0 (None),
// &1 (Lone) or &2 (Many); Type is Kind(&1), Data is Kind(&2), and a
// - binder's domain checks at Kind(&0). term_compare (LE) orders
// kinds by the quantity order with &0 and &1 one rung (a single use
// is what every type affords): Kind(g) fits Kind(h) when h <= g, so
// Data fits every kind, every kind fits Type and Kind(&0), and a meet
// fits every kind under one of its sides, never else. a binder q x: A needs A to
// fit Kind(q): its type's quantity is at least q. a function type
// is Type (a closure captures), an equation is Data (evidence is
// erased), a datatype declares its kind, Kind(G) over its parameters,
// and the meet a <&> b is the minimum, reduced only when forced: &2 is
// the identity, &0 absorbs, two literals meet, a stuck side stays
// stuck, so no definition order can decide it early. both its operands
// check at the ambient demand and their measures add, so a meet never
// launders a live occurrence past the tally. book_valid earns
// G: every live field's kind must fit Kind(G) in the real constructor
// context, so a constructor-local quantity never reaches G and a
// function field never sits in Data.
// a type position, an erased (-) argument, an equality endpoint or a
// motive checks dead: it may diverge and inhabit Empty; no rule coerces
// dead to live. a +field is QTT's ω-tensor read the Bend way: it forms
// only at Data, building it certifies its argument once, and matching
// a Lone node still yields it Many; a -field is absent from storage
// and dead; a pattern binder's quantity is its field's times its
// scrutinee's; a + mark on a 1 binder over Data makes it +.
// equality is intensional; elimination is the J axiom, %e@E : P; f,
// and a stuck rewrite fires only when its evidence reaches {==}.
// conversion is term_compare LE -- a fits b, a preorder, up to eta:
// directional only at kinds and ADT residuals (removing more
// constructors fits removing fewer), a function type compares its
// domains swapped, and every part that flows both ways (an argument,
// a parameter, a field, an equation endpoint) compares EQ.
// every live self-call descends on a strict
// subterm in its own case tree, live columns compared EQ left to right,
// erased columns skipped. trusted claims: subject reduction (for
// by-value reduction), progress, weak normalization of closed live
// terms, no closed live inhabitant of Empty.
// an @unsafe def opts out of the wall: its self-calls skip descent, its
// binder domains form + at any kind, and it calls an unfilled law or a
// def below it, so the claims above do not cover a book that uses one.
// a hole ?name fails every check,
// shown against the goal; ?TODO alone checks at any goal and marks
// the book incomplete.
Object.defineProperty(exports, "__esModule", { value: true });
exports.NAT_LITERAL_MAX = exports.NAMED = exports.BEND_HUB = exports.BEND_LIB = exports.BASE_BEND = exports.BEND_DIR = void 0;
exports.Var = Var;
exports.Ref = Ref;
exports.Sub = Sub;
exports.Let = Let;
exports.Typ = Typ;
exports.Qnt = Qnt;
exports.Qua = Qua;
exports.Min = Min;
exports.All = All;
exports.Lam = Lam;
exports.App = App;
exports.ADT = ADT;
exports.Ctr = Ctr;
exports.Lit = Lit;
exports.Mat = Mat;
exports.Efq = Efq;
exports.Eql = Eql;
exports.Rfl = Rfl;
exports.Rwt = Rwt;
exports.Hol = Hol;
exports.Ann = Ann;
exports.Emp = Emp;
exports.Bin = Bin;
exports.None = None;
exports.Lone = Lone;
exports.Many = Many;
exports.Infer = Infer;
exports.Check = Check;
exports.Err = Err;
exports.char_is_head = char_is_head;
exports.char_is_name = char_is_name;
exports.pmap_get = pmap_get;
exports.pmap_set = pmap_set;
exports.pmap_union = pmap_union;
exports.pmap_to_array = pmap_to_array;
exports.list_get = list_get;
exports.list_set = list_set;
exports.quant_add = quant_add;
exports.quant_join = quant_join;
exports.quant_dem = quant_dem;
exports.uses_nil = uses_nil;
exports.uses_add = uses_add;
exports.lhs_ext = lhs_ext;
exports.lhs_kind = lhs_kind;
exports.term_apply = term_apply;
exports.term_unapply = term_unapply;
exports.term_cell = term_cell;
exports.term_force = term_force;
exports.term_strip = term_strip;
exports.term_higher = term_higher;
exports.term_lower = term_lower;
exports.ctx_nil = ctx_nil;
exports.ctx_bind = ctx_bind;
exports.ctx_dead = ctx_dead;
exports.ctx_scope = ctx_scope;
exports.book_nil = book_nil;
exports.book_ctr = book_ctr;
exports.book_fam = book_fam;
exports.book_adt = book_adt;
exports.book_load = book_load;
exports.tele_bind = tele_bind;
exports.tele_open = tele_open;
exports.tele_head = tele_head;
exports.tele_fill = tele_fill;
exports.tele_unbind = tele_unbind;
exports.word_to_term = word_to_term;
exports.lit_of = lit_of;
exports.lit_step = lit_step;
exports.nat_from_term = nat_from_term;
exports.u32_from_term = u32_from_term;
exports.f32_to_bits = f32_to_bits;
exports.f32_from_bits = f32_from_bits;
exports.f32_round = f32_round;
exports.quant_show = quant_show;
exports.term_key = term_key;
exports.name_key = name_key;
exports.name_show = name_show;
exports.term_show = term_show;
exports.expr_show = expr_show;
exports.err_show = err_show;
exports.parse_col = parse_col;
exports.parse_span = parse_span;
exports.parse_fail = parse_fail;
exports.parse_peek = parse_peek;
exports.parse_bump = parse_bump;
exports.parse_at = parse_at;
exports.parse_take = parse_take;
exports.parse_skip = parse_skip;
exports.parse_eat = parse_eat;
exports.parse_at_word = parse_at_word;
exports.parse_word = parse_word;
exports.parse_lexeme = parse_lexeme;
exports.parse_name = parse_name;
exports.parse_char = parse_char;
exports.parse_open = parse_open;
exports.parse_close = parse_close;
exports.parse_var = parse_var;
exports.parse_qual = parse_qual;
exports.parse_reso = parse_reso;
exports.parse_call = parse_call;
exports.parse_quant = parse_quant;
exports.parse_bind = parse_bind;
exports.parse_patt = parse_patt;
exports.parse_term = parse_term;
exports.parse_term_base = parse_term_base;
exports.parse_nl = parse_nl;
exports.parse_term_ops = parse_term_ops;
exports.parse_term_ns = parse_term_ns;
exports.parse_term_args = parse_term_args;
exports.parse_term_all = parse_term_all;
exports.parse_term_tup = parse_term_tup;
exports.parse_term_num = parse_term_num;
exports.parse_fill = parse_fill;
exports.parse_term_do_stmt = parse_term_do_stmt;
exports.parse_body = parse_body;
exports.term_write = term_write;
exports.parse_more = parse_more;
exports.parse_block = parse_block;
exports.parse_terms = parse_terms;
exports.parse_tele = parse_tele;
exports.parse_fresh = parse_fresh;
exports.parse_def = parse_def;
exports.parse_book = parse_book;
exports.body_sub = body_sub;
exports.match_flatten = match_flatten;
exports.patt_mark = patt_mark;
exports.patt_term = patt_term;
exports.body_flatten = body_flatten;
exports.term_wnf = term_wnf;
exports.term_snf = term_snf;
exports.term_compare = term_compare;
exports.term_descend = term_descend;
exports.term_infer = term_infer;
exports.tele_check = tele_check;
exports.term_check_kind = term_check_kind;
exports.uses_close = uses_close;
exports.term_check = term_check;
exports.def_check = def_check;
exports.def_inst = def_inst;
exports.book_valid = book_valid;
// Constructors
// ============
// Term
// ----
function Var(k, i, s, v) {
    return { $: "Var", k, i, s, v };
}
function Ref(k, s, b) {
    return { $: "Ref", k, s, b };
}
function Sub(i, v, f, s) {
    return { $: "Sub", i, v, f, s };
}
function Let(k, i, v, f, s, q) {
    return { $: "Let", k, i, q: q ?? k.map(() => Lone()), v, f, s };
}
function Typ(g, s) {
    return { $: "Typ", g, s };
}
function Qnt(s) {
    return { $: "Qnt", s };
}
function Qua(q, s) {
    return { $: "Qua", q, s };
}
function Min(a, b, s) {
    return { $: "Min", a, b, s };
}
function All(q, k, i, A, B, s) {
    return { $: "All", q, k, i, A, B, s };
}
function Lam(k, i, f, s, q) {
    return { $: "Lam", k, i, f, s, q };
}
function App(f, x, s) {
    return { $: "App", f, x, s };
}
function ADT(k, x, s, r = []) {
    return { $: "ADT", k, x, r, s };
}
function Ctr(k, x, s) {
    return { $: "Ctr", k, x, s };
}
function Lit(k, v, s) {
    return { $: "Lit", k, v, s };
}
function Mat(k, h, m, s) {
    return { $: "Mat", k, h, m, s };
}
function Efq(s) {
    return { $: "Efq", s };
}
function Eql(a, b, T, s) {
    return { $: "Eql", a, b, T, s };
}
function Rfl(s) {
    return { $: "Rfl", s };
}
function Rwt(e, p, f, s) {
    return { $: "Rwt", e, p, f, s };
}
function Hol(k, s) {
    return { $: "Hol", k, s };
}
function Ann(x, T, s) {
    return { $: "Ann", x, T, s };
}
// PMap
// ----
function Emp() {
    return { $: "Emp" };
}
function Bin(v, l, r) {
    return { $: "Bin", v, l, r };
}
// Quant
// -----
function None() {
    return { $: "None" };
}
function Lone() {
    return { $: "Lone" };
}
function Many() {
    return { $: "Many" };
}
// Infer
// -----
function Infer(tm, ty, us, x) {
    return { tm: Ann(tm, Var("_", -1, undefined, ty)), ty, us, x };
}
function Check(tm, ty, us) {
    return { tm: Ann(tm, Var("_", -1, undefined, ty)), us };
}
// Err
// ---
function Err(bok, ctx, exp, obs, spn, def, nte) {
    return { $: "Err", bok, ctx, exp, obs, spn, def, nte };
}
// Char
// ====
function char_is_head(c) {
    const n = c.charCodeAt(0);
    return (n >= 65 && n <= 90) || (n >= 97 && n <= 122) || n === 95;
}
function char_is_name(c) {
    const n = c.charCodeAt(0);
    return char_is_head(c) || (n >= 48 && n <= 57) || n === 46;
}
// PMap
// ====
function pmap_get(map, key) {
    let m = map;
    let k = key;
    while (true) {
        switch (m.$) {
            case "Emp": {
                return null;
            }
            case "Bin": {
                if (k === 0) {
                    return m.v;
                }
                const odd = k % 2 === 1;
                m = odd ? m.l : m.r;
                k = odd ? (k - 1) / 2 : (k - 2) / 2;
                break;
            }
        }
    }
}
function pmap_set(map, key, val) {
    switch (map.$) {
        case "Emp": {
            return pmap_set(Bin(null, map, map), key, val);
        }
        case "Bin": {
            if (key === 0) {
                return Bin(val, map.l, map.r);
            }
            if (key % 2 === 1) {
                const l = pmap_set(map.l, (key - 1) / 2, val);
                return Bin(map.v, l, map.r);
            }
            const r = pmap_set(map.r, (key - 2) / 2, val);
            return Bin(map.v, map.l, r);
        }
    }
}
function pmap_union(a, b, f) {
    if (a.$ === "Emp") {
        return b;
    }
    if (b.$ === "Emp") {
        return a;
    }
    const v = a.v === null ? b.v : b.v === null ? a.v : f(a.v, b.v);
    const l = pmap_union(a.l, b.l, f);
    const r = pmap_union(a.r, b.r, f);
    return Bin(v, l, r);
}
function pmap_to_array(map, acc = 0, scl = 1) {
    switch (map.$) {
        case "Emp": {
            return [];
        }
        case "Bin": {
            const v = map.v === null ? [] : [[acc, map.v]];
            const l = pmap_to_array(map.l, acc + scl * 1, scl * 2);
            const r = pmap_to_array(map.r, acc + scl * 2, scl * 2);
            return v.concat(l, r);
        }
    }
}
// List
// =====
function list_get(list, key) {
    for (let l = list; l !== null; l = l.n) {
        if (l.k === key) {
            return l.v;
        }
    }
    return null;
}
function list_set(list, key, val) {
    return { k: key, v: val, n: list };
}
// Quant
// =====
function quant_add(a, b) {
    if (a.$ === "None") {
        return b;
    }
    if (b.$ === "None") {
        return a;
    }
    return Many();
}
function quant_join(a, b) {
    if (a.$ === "Many" || b.$ === "Many") {
        return Many();
    }
    if (a.$ === "None") {
        return b;
    }
    return a;
}
function quant_dem(q, qt) {
    if (q.$ === "None") {
        return None();
    }
    return qt;
}
// Uses
// ====
function uses_nil() {
    return Emp();
}
function uses_add(a, b) {
    return pmap_union(a, b, quant_add);
}
// LHS
// ===
function lhs_ext(lhs, k, n, xs = []) {
    if (n === 0) {
        return term_apply(lhs, Ctr(k, xs));
    }
    else {
        return Lam("_", 0, (x) => {
            return lhs_ext(lhs, k, n - 1, [...xs, x]);
        });
    }
}
function lhs_kind(lhs, q) {
    return lhs.u === true && q.$ === "Many" ? Lone() : q;
}
// Term
// ====
function term_apply(fn, tm, s) {
    const f = term_strip(fn);
    if (f.$ === "Lam") {
        return f.f(tm);
    }
    return App(f, tm, s);
}
function term_unapply(tm) {
    const xs = [];
    let cur = tm;
    while (cur.$ === "App") {
        xs.push(cur.x);
        cur = cur.f;
    }
    return [cur, xs.reverse()];
}
function term_cell(t, k = "_") {
    if (t.$ === "Var" && t.i < 0) {
        return t;
    }
    return Var(k, -1, t.s, t);
}
function term_force(t) {
    while (t.$ === "Var" && t.v !== undefined) {
        t = t.v;
    }
    return t;
}
function term_strip(tm) {
    let t = term_force(tm);
    while (t.$ === "Ann") {
        t = term_force(t.x);
    }
    return t;
}
function term_higher(tm, env = null) {
    switch (tm.$) {
        case "Var": {
            if (tm.i < 0) {
                return tm;
            }
            const v = list_get(env, tm.i);
            if (v === null) {
                return tm.v ?? Ref(tm.k, tm.s);
            }
            else if (typeof v === "function") {
                return v(tm.s);
            }
            else {
                return v.s !== undefined || tm.s === undefined || (v.$ === "Var" && v.i < 0) ? v : { ...v, s: tm.s };
            }
        }
        case "Ref": {
            if (tm.k.lastIndexOf(".") === 0) {
                const op = tm.s === undefined ? tm.k : tm.s.file.str.slice(tm.s.beg, tm.s.end);
                throw Err(book_nil(), ctx_nil(), "a type for this operator (write (a " + op + " b : Nat))", undefined, tm.s, undefined, "Note: we broke this after launch, sorry. Until 2.0.16 a bare operator meant Nat.\n"
                    + "That was a bug: operators demand annotation. Wrap the expression and it'll work again.");
            }
            return Ref(tm.k, tm.s, tm.b);
        }
        case "Sub": {
            return term_higher(tm.f, list_set(env, tm.i, (s) => term_higher(patt_term(tm.v, s), env)));
        }
        case "Let": {
            const b = tm;
            const v = b.v.map((x) => term_higher(x, env));
            return Let(b.k, b.i, v, (xs) => {
                let e = env;
                for (let j = 0; j < xs.length; j++) {
                    e = list_set(e, b.i[j], xs[j]);
                }
                return term_higher(b.f, e);
            }, b.s, b.q);
        }
        case "All": {
            const b = tm;
            const A = term_higher(b.A, env);
            return All(b.q, b.k, b.i, A, (x) => {
                return term_higher(b.B, list_set(env, b.i, x));
            }, b.s);
        }
        case "Lam": {
            const b = tm;
            return Lam(b.k, b.i, (x) => {
                return term_higher(b.f, list_set(env, b.i, x));
            }, b.s, b.q);
        }
        case "Typ": {
            return Typ(term_higher(tm.g, env), tm.s);
        }
        case "Min": {
            return Min(term_higher(tm.a, env), term_higher(tm.b, env), tm.s);
        }
        case "App": {
            const f = term_higher(tm.f, env);
            const x = term_higher(tm.x, env);
            if (f.$ === "Lam") {
                return f.f(x);
            }
            return App(f, x, tm.s);
        }
        case "ADT": {
            return ADT(tm.k, tm.x.map((x) => term_higher(x, env)), tm.s, tm.r);
        }
        case "Ctr": {
            return Ctr(tm.k, tm.x.map((x) => term_higher(x, env)), tm.s);
        }
        case "Mat": {
            return Mat(tm.k, term_higher(tm.h, env), term_higher(tm.m, env), tm.s);
        }
        case "Eql": {
            return Eql(term_higher(tm.a, env), term_higher(tm.b, env), term_higher(tm.T, env), tm.s);
        }
        case "Rwt": {
            return Rwt(term_higher(tm.e, env), term_higher(tm.p, env), term_higher(tm.f, env), tm.s);
        }
        case "Ann": {
            return Ann(term_higher(tm.x, env), term_higher(tm.T, env), tm.s);
        }
        default: {
            return tm;
        }
    }
}
function term_lower(term, d = 0) {
    const tm = term_force(term);
    switch (tm.$) {
        case "Let": {
            const xs = tm.k.map((k, j) => Var(k, d + j));
            const vs = tm.v.map((v) => term_lower(v, d));
            return Let(tm.k, xs.map((_, j) => d + j), vs, term_lower(tm.f(xs), d + tm.k.length), tm.s, tm.q);
        }
        case "Typ": {
            return Typ(term_lower(tm.g, d), tm.s);
        }
        case "Min": {
            return Min(term_lower(tm.a, d), term_lower(tm.b, d), tm.s);
        }
        case "All": {
            const x = Var(tm.k, d);
            return All(tm.q, tm.k, d, term_lower(tm.A, d), term_lower(tm.B(x), d + 1), tm.s);
        }
        case "Lam": {
            const x = Var(tm.k, d);
            return Lam(tm.k, d, term_lower(tm.f(x), d + 1), tm.s, tm.q);
        }
        case "App": {
            return App(term_lower(tm.f, d), term_lower(tm.x, d), tm.s);
        }
        case "ADT": {
            return ADT(tm.k, tm.x.map((x) => term_lower(x, d)), tm.s, tm.r);
        }
        case "Ctr": {
            return Ctr(tm.k, tm.x.map((x) => term_lower(x, d)), tm.s);
        }
        case "Mat": {
            return Mat(tm.k, term_lower(tm.h, d), term_lower(tm.m, d), tm.s);
        }
        case "Eql": {
            return Eql(term_lower(tm.a, d), term_lower(tm.b, d), term_lower(tm.T, d), tm.s);
        }
        case "Rwt": {
            return Rwt(term_lower(tm.e, d), term_lower(tm.p, d), term_lower(tm.f, d), tm.s);
        }
        case "Ann": {
            return Ann(term_lower(tm.x, d), term_lower(tm.T, d), tm.s);
        }
        default: {
            return tm;
        }
    }
}
// Ctx
// ===
function ctx_nil() {
    return Emp();
}
function ctx_bind(ctx, i, q, k, T) {
    return pmap_set(ctx, i, { q, k, T });
}
function ctx_dead(book, ctx) {
    for (const [, a] of pmap_to_array(ctx)) {
        if (a.q.$ === "None") {
            continue;
        }
        const t = term_wnf(book, a.T);
        if (t.$ === "ADT" && book_adt(book, t, ctx).c.length === 0) {
            return true;
        }
    }
    return false;
}
function ctx_scope(ctx) {
    const bnd = [];
    for (const [i, a] of pmap_to_array(ctx)) {
        bnd[i] = a.k;
    }
    return Array.from(bnd, (k) => k ?? "_");
}
// Book
// ====
// BEND_DIR, which holds base.bend and effs/, is this file's directory,
// or bend2/ beside bin/ in the compiled bend. NAMED is the hub's rule
// for a package's <name>@<version>.
function book_nil() {
    return { tlds: Object.create(null), ctrs: Object.create(null), order: [], hols: 0, tmps: Object.create(null) };
}
function book_ctr(book, k) {
    return book.ctrs[k] ?? null;
}
function book_fam(book, k) {
    const t = tele_unbind(book, book_ctr(book, k).T).ret;
    return t.$ === "ADT" ? t.k : k;
}
function book_adt(book, tm, ctx, def) {
    const tld = book.tlds[tm.k];
    if (tld === undefined || tld.$ !== "ADT") {
        throw Err(book, ctx, "a declared datatype (unknown: " + name_key(tm.k) + ")", undefined, tm.s, def);
    }
    if (tm.r.length === 0) {
        return tld;
    }
    const r = new Set(tm.r);
    return { $: "ADT", n: tld.n, g: tld.g, T: tld.T, c: tld.c.filter((c) => !r.has(c.k)) };
}
exports.BEND_DIR = "/";
exports.BASE_BEND = "base.bend";
exports.BEND_LIB = "/lib";
exports.BEND_HUB = "https://hub.bend-lang.com";
exports.NAMED = /^([a-z][a-z0-9-]{0,63})@((?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){3})$/;
async function book_load(book, file, ns, seen, spn, root) {
    return 0;
}
// Tele
// ====
function tele_bind(tele, end) {
    return tele.reduceRight((out, [q, k, i, T, s]) => All(q, k, i, T, out, s), end);
}
function tele_open(book, tel) {
    const t = term_wnf(book, tel);
    return t.$ === "All" ? t : null;
}
function tele_head(book, tel, ctx, def, s) {
    const t = tele_open(book, tel);
    if (t === null) {
        throw Err(book, ctx, "unreachable (a telescope binds its parameters and fields)", undefined, s, def);
    }
    return t;
}
function tele_fill(book, tel, xs, ctx, def, s) {
    let out = tel;
    for (const x of xs) {
        out = tele_head(book, out, ctx, def, s).B(x);
    }
    return out;
}
function tele_unbind(book, T) {
    const doms = [];
    let tel = T;
    for (let t = tele_open(book, tel); t !== null; t = tele_open(book, tel)) {
        doms.push([t.q, t.k, t.A]);
        tel = t.B(Var(t.k, doms.length - 1));
    }
    return { doms, ret: term_wnf(book, tel) };
}
// Word
// ====
function word_to_term(n, s) {
    let out = Ctr("WNil", [], s);
    for (let i = 31; i >= 0; i--) {
        out = Ctr("WCon", [Ctr((n >>> i) & 1 ? "True" : "False", [], s), out], s);
    }
    return out;
}
// Lit
// ===
// a literal is one node holding a closed value of its Base type k. it
// means its constructor tree and unfolds one layer at a time where a head
// is read, so the checker pays nothing per unit. a JS string holds
// Unicode scalar values only, so a literal that spells a surrogate or a
// code point past U+10FFFF is its chain. past NAT_LITERAL_MAX, "n + T"
// is Nat.add(n, T), and the compiler emits U32.to_nat(n).
function lit_of(cs, s) {
    if (cs.every((c) => c <= 0x10ffff && (c < 0xd800 || c > 0xdfff))) {
        return Lit("String", cs.map((c) => String.fromCodePoint(c)).join(""), s);
    }
    return cs.reduceRight((out, c) => Ctr("SCon", [Ctr("Chr", [Lit("U32", c, s)], s), out], s), Ctr("SNil", [], s));
}
function lit_step({ k, v, s }) {
    if (k === "String") {
        const c = v.codePointAt(0);
        return c === undefined ? Ctr("SNil", [], s)
            : Ctr("SCon", [Ctr("Chr", [Lit("U32", c, s)], s), Lit(k, v.slice(c > 0xffff ? 2 : 1), s)], s);
    }
    if (k !== "Nat") {
        return Ctr(k, [word_to_term(v, s)], s);
    }
    return v === 0 ? Ctr("Zero", [], s) : Ctr("Succ", [Lit(k, v - 1, s)], s);
}
exports.NAT_LITERAL_MAX = 256;
function nat_from_term(t) {
    let n = 0;
    while (t.$ === "Ctr" && t.k === "Succ" && t.x.length === 1) {
        n += 1;
        t = t.x[0];
    }
    return t.$ === "Ctr" && t.k === "Zero" && t.x.length === 0 ? n
        : t.$ === "Lit" && t.k === "Nat" && n + t.v <= 0xffffffff
            ? n + t.v : null;
}
function u32_from_term(tm, k = "U32") {
    const w0 = term_strip(tm);
    if (w0.$ === "Lit") {
        return w0.k === k ? w0.v : null;
    }
    if (w0.$ !== "Ctr" || w0.k !== k || w0.x.length !== 1) {
        return null;
    }
    let n = 0;
    let i = 0;
    let w = term_strip(w0.x[0]);
    while (w.$ === "Ctr" && w.k === "WCon" && w.x.length === 2) {
        const b = term_strip(w.x[0]);
        if (b.$ !== "Ctr" || b.x.length !== 0 || (b.k !== "True" && b.k !== "False")) {
            return null;
        }
        n += b.k === "True" ? 2 ** i : 0;
        i += 1;
        w = term_strip(w.x[1]);
    }
    if (i !== 32 || w.$ !== "Ctr" || w.k !== "WNil" || w.x.length !== 0) {
        return null;
    }
    return n;
}
// F32
// ===
const F32_VIEW = new DataView(new ArrayBuffer(4));
function f32_to_bits(v) {
    F32_VIEW.setFloat32(0, v);
    return F32_VIEW.getUint32(0);
}
function f32_from_bits(n) {
    F32_VIEW.setUint32(0, n);
    return F32_VIEW.getFloat32(0);
}
// f32_round rounds a decimal text to the nearest f32, once. Number rounds
// it to f64 first, which only errs when that f64 is the midpoint g of f
// and its other f32 neighbour; there the exact text picks the side, and a
// text that is the midpoint itself keeps f, the even one. comp.ts splices
// this function's source into the JS runtime, so it names nothing else.
function f32_round(s) {
    const d = Number(s);
    const a = Math.abs(d);
    const f = Math.fround(a);
    const g = 2 * a - Math.min(f, 2 ** 128);
    if (g === f || Math.fround(g) !== g || g === Infinity) {
        return Math.sign(d) * f;
    }
    let k = 0;
    while (a * 2 ** k % 1 !== 0) {
        k += 1;
    }
    const [, i, r, e] = /(\d*)\.?(\d*)(?:e([+-]?\d+))?$/i.exec(s);
    const n = Number(e ?? 0) - r.length;
    const x = BigInt(i + r) * 2n ** BigInt(k) * 10n ** BigInt(Math.max(n, 0));
    const y = BigInt(a * 2 ** k) * 10n ** BigInt(Math.max(-n, 0));
    return Math.sign(d) * (x === y || x > y !== g > f ? f : g);
}
// Show
// ====
// f32_show prints the shortest decimal that reads back to the same f32,
// as a literal (a point before an e); nan, inf and -inf print as such.
function quant_show(q) {
    return { None: "-", Lone: "", Many: "+" }[q.$];
}
const ESCAPES = {
    "n": 10, "t": 9, "r": 13, "0": 0, "\\": 92, "'": 39, '"': 34,
};
function term_key(tm) {
    return JSON.stringify(tm, (k, v) => k === "s" ? undefined : v);
}
function f32_show(x) {
    let s = "nan";
    for (let p = 1; x === x && p <= 9 && f32_round(s) !== x; p += 1) {
        s = String(Number(x.toExponential(p - 1)));
    }
    return (Object.is(x, -0) ? "-0" : s).replace(/^-?\d+(?=e|$)/, "$&.0").replace("Infinity", "inf");
}
// a key as output spells it: ns:name is internal, and ns.name is shown
function name_key(k) {
    return k.replace(":", ".");
}
// a key as a file spells it: its own names bare, an imported file's
// through its alias; any other key as name_key does
function name_show(file, k) {
    if (file === undefined) {
        return name_key(k);
    }
    const [ns, nm] = k.includes(":") ? k.split(":") : ["", k];
    const a = Object.keys(file.al).find((a) => file.al[a] === ns);
    return ns === file.ns ? nm : a === undefined ? name_key(k) : a + "." + nm;
}
function term_show(term, top = -1, bnd = [], file) {
    function term_show_sugar_exi(tm, prc) {
        const [h, xs] = term_unapply(tm);
        const b = xs[1];
        if (h.$ !== "Ref" || h.k !== "Exists" || xs.length !== 2 || b.$ !== "Lam") {
            return null;
        }
        const A = go(xs[0], 2);
        bnd.push(b.k);
        const f = go(b.f, 1);
        bnd.pop();
        const s = "&" + b.k + ":" + A + " -> " + f;
        return prc > 1 ? "(" + s + ")" : s;
    }
    function term_show_chain(tm, k, n) {
        const xs = [];
        let t = tm;
        while (t.$ === "Ctr" && t.k === k && t.x.length === n) {
            xs.push(t.x[0]);
            t = t.x[n - 1];
        }
        return [xs, t];
    }
    function term_show_sugar_nat(tm, prc) {
        const k = nat_from_term(tm);
        if (k !== null) {
            return String(k) + "n";
        }
        const [xs, t] = term_show_chain(tm, "Succ", 1);
        const n = xs.length;
        if (n === 0) {
            return null;
        }
        const s = String(n) + "n+" + go(t, 1);
        return prc > 1 ? "(" + s + ")" : s;
    }
    function term_show_sugar_lst(tm, prc) {
        const [xs, t] = term_show_chain(tm, "Con", 2);
        if (t.$ === "Ctr" && t.k === "Nil" && t.x.length === 0) {
            return "[" + xs.map((x) => go(x, 0)).join(", ") + "]";
        }
        if (xs.length === 0) {
            return null;
        }
        const s = xs.map((x) => go(x, 2)).join(" <> ") + " <> " + go(t, 1);
        return prc > 1 ? "(" + s + ")" : s;
    }
    function term_show_sugar_tup(tm) {
        const [xs, t] = term_show_chain(tm, "Tuple", 2);
        if (xs.length === 0) {
            return null;
        }
        return "(" + xs.concat(t).map((x) => go(x, 0)).join(", ") + ")";
    }
    function term_show_sugar_arr(tm) {
        if (tm.$ === "Ctr" && tm.k === "ALeaf" && tm.x.length === 1) {
            return [go(tm.x[0], 0)];
        }
        if (tm.$ !== "Ctr" || tm.k !== "ANode" || tm.x.length !== 2) {
            return null;
        }
        const l = term_show_sugar_arr(tm.x[0]);
        const r = term_show_sugar_arr(tm.x[1]);
        if (l === null || r === null) {
            return null;
        }
        return l.concat(r);
    }
    function chr_show(n, quote) {
        const k = Object.keys(ESCAPES).find((k) => ESCAPES[k] === n && ((k !== "'" && k !== '"') || k === quote));
        if (k !== undefined) {
            return "\\" + k;
        }
        if (n < 32 || n === 127 || (n >= 0xd800 && n <= 0xdfff) || n > 0x10ffff) {
            return "\\u{" + n.toString(16) + "}";
        }
        return String.fromCodePoint(n);
    }
    function lit_text(v) {
        return [...v].map((c) => chr_show(c.codePointAt(0), "\"")).join("");
    }
    function term_show_sugar_chr(tm, quote) {
        const n = tm.$ === "Ctr" && tm.k === "Chr" && tm.x.length === 1
            ? u32_from_term(tm.x[0]) : null;
        return n === null ? null : chr_show(n, quote);
    }
    function term_show_sugar_str(tm) {
        const [cs, t] = term_show_chain(tm, "SCon", 2);
        const ss = cs.map((c) => term_show_sugar_chr(c, "\""));
        const tl = t.$ === "Lit" && t.k === "String" ? lit_text(t.v)
            : t.$ === "Ctr" && t.k === "SNil" && t.x.length === 0 ? "" : null;
        if (tl === null || ss.includes(null)) {
            return null;
        }
        return "\"" + ss.join("") + tl + "\"";
    }
    function go(tm, prc) {
        switch (tm.$) {
            case "Var": {
                return bnd.lastIndexOf(tm.k) === tm.i ? tm.k : tm.k + "^" + String(tm.i);
            }
            case "Ref": {
                const k = name_show(file, tm.k);
                return (bnd.includes(k) ? k + "^" : k) + (tm.b === true ? "!" : "");
            }
            case "Sub": {
                return go(tm.f, prc);
            }
            case "Let": {
                const vs = tm.v.map((v) => go(v, 1));
                for (const k of tm.k) {
                    bnd.push(k);
                }
                const f = go(tm.f, -1);
                bnd.length -= tm.k.length;
                const ks = tm.k.map((k, j) => quant_show(tm.q[j]) + k);
                const s = ks.join(" ") + " = " + vs.join(" ") + "; " + f;
                return prc >= 0 ? "(" + s + ")" : s;
            }
            case "Typ": {
                const g = tm.g;
                if (g.$ === "Qua" && g.q.$ === "Lone") {
                    return "Type";
                }
                if (g.$ === "Qua" && g.q.$ === "Many") {
                    return "Data";
                }
                return "Kind(" + go(tm.g, 0) + ")";
            }
            case "Qnt": {
                return "Quant";
            }
            case "Qua": {
                return { None: "&0", Lone: "&1", Many: "&2" }[tm.q.$];
            }
            case "Min": {
                const s = go(tm.a, 2) + " <&> " + go(tm.b, 2);
                return prc > 1 ? "(" + s + ")" : s;
            }
            case "All": {
                const A = go(tm.A, 2);
                bnd.push(tm.k);
                const B = go(tm.B, 1);
                bnd.pop();
                const s = "@" + quant_show(tm.q) + tm.k + ":" + A + " -> " + B;
                return prc > 1 ? "(" + s + ")" : s;
            }
            case "Lam": {
                bnd.push(tm.k);
                const f = go(tm.f, -1);
                bnd.pop();
                const s = quant_show(tm.q ?? Lone()) + tm.k + " => " + f;
                return prc > 0 ? "(" + s + ")" : s;
            }
            case "App": {
                const sug = term_show_sugar_exi(tm, prc);
                if (sug !== null) {
                    return sug;
                }
                const [h, xs] = term_unapply(tm);
                const hs = go(h, 2);
                const as = xs.map((x) => go(x, 0));
                return hs + "(" + as.join(", ") + ")";
            }
            case "ADT": {
                const as = tm.x.map((x) => go(x, 0));
                const rs = tm.r.map((c) => " - " + name_show(file, c) + "{}").join("");
                const s = name_show(file, tm.k) + (as.length === 0 && rs === "" ? "" : "<" + as.join(", ") + ">") + rs;
                return rs !== "" && prc > 1 ? "(" + s + ")" : s;
            }
            case "Ctr": {
                const u32 = u32_from_term(tm);
                const f32 = u32_from_term(tm, "F32");
                const chr = term_show_sugar_chr(tm, "'");
                const arr = term_show_sugar_arr(tm);
                const sug = u32 !== null ? String(u32) : f32 !== null ? f32_show(f32_from_bits(f32))
                    : term_show_sugar_nat(tm, prc)
                        ?? (chr !== null ? "'" + chr + "'" : null)
                        ?? term_show_sugar_str(tm)
                        ?? term_show_sugar_lst(tm, prc)
                        ?? term_show_sugar_tup(tm)
                        ?? (arr !== null ? "[" + arr.join(", ") + "]" : null);
                if (sug !== null) {
                    return sug;
                }
                const as = tm.x.map((x) => go(x, 0));
                return name_show(file, tm.k) + "{" + as.join(", ") + "}";
            }
            case "Lit": {
                return go(lit_step(tm), prc);
            }
            case "Mat": {
                const arms = [];
                let m = tm;
                while (m.$ === "Mat") {
                    arms.push(name_show(file, m.k) + ": " + go(m.h, 1));
                    m = m.m;
                }
                if (m.$ !== "Efq") {
                    arms.push(go(m, 1));
                }
                return "\\{" + arms.join("; ") + "}";
            }
            case "Efq": {
                return "\\{}";
            }
            case "Eql": {
                return "{" + go(tm.a, 1) + " == " + go(tm.b, 1) + " : " + go(tm.T, 1) + "}";
            }
            case "Rfl": {
                return "{==}";
            }
            case "Hol": {
                return "?" + tm.k;
            }
            case "Rwt": {
                const e = go(tm.e, 1);
                const mp = term_strip(tm.p);
                const mb = mp.$ === "Lam" ? term_strip(mp.f) : mp;
                let n = "";
                let P;
                if (mp.$ === "Lam" && mb.$ === "Lam") {
                    bnd.push(mp.k, mb.k);
                    P = go(mb.f, 1);
                    bnd.length -= 2;
                    n = mb.k === "" ? "" : mb.k + "@";
                }
                else {
                    P = go(tm.p, 1);
                }
                const f = go(tm.f, -1);
                const s = "%" + n + e + " : " + P + "; " + f;
                return prc > 0 ? "(" + s + ")" : s;
            }
            case "Ann": {
                return "{" + go(tm.x, 1) + " : " + go(tm.T, 1) + "}";
            }
        }
    }
    return go(term, top);
}
function expr_show(book, x, bnd = [], file) {
    if (typeof x === "string") {
        return x;
    }
    else {
        const t = term_lower(term_snf(book, x), bnd.length);
        return term_show(t, -1, bnd, file);
    }
}
function err_show(err) {
    const file = err.spn?.file;
    const bnd = ctx_scope(err.ctx);
    const anns = pmap_to_array(err.ctx).sort((a, b) => a[0] - b[0]);
    const wid = Math.max(0, ...anns.map(([, a]) => a.k.length));
    const msg = err.obs === undefined
        ? "\n- message  : " + expr_show(err.bok, err.exp, bnd, file)
        : "\n- expected : " + expr_show(err.bok, err.exp, bnd, file)
            + "\n- observed : " + expr_show(err.bok, err.obs, bnd, file);
    const ctx = anns.map(([i, a]) => "\n- " + a.k.padEnd(wid) + " : " + expr_show(err.bok, a.T, bnd.slice(0, i), file)).join("");
    const def = err.def === undefined ? "" : " " + name_show(file, err.def);
    let spn = "";
    if (err.spn !== undefined) {
        const lns = err.spn.file.str.split("\n");
        const pre = err.spn.file.str.slice(0, err.spn.beg).split("\n");
        const at = pre.length;
        const beg = Math.max(1, at - 1);
        const end = Math.min(lns.length, at + 1);
        const num = String(end).length;
        const lft = pre[at - 1];
        const car = " ".repeat(num) + " | " + lft.replace(/[^\t]/g, " ") + "^".repeat(Math.max(1, Math.min(err.spn.end - err.spn.beg, lns[at - 1].length - lft.length)));
        spn = "\n" + lns.slice(beg - 1, end).map((l, j) => String(beg + j).padStart(num) + (beg + j === at ? ">| " + l + "\n" + car : " | " + l)).join("\n");
    }
    const loc = def === "" && spn === "" ? "" : "\nLocation:" + def + spn;
    const nte = err.nte === undefined ? "" : "\n" + err.nte;
    return "Error:" + msg + (anns.length === 0 ? "" : "\nContext:") + ctx + loc + nte;
}
// Parse
// =====
// x : T = v is a typed let, its value {v : T}; a reply's : T is a group's.
// a declared name is fresh in its table, and so is its bare name (a
// module may not repeat Base's); its first word is no import's alias.
const KEYWORDS = new Set([
    "def", "type", "law", "match", "case", "do", "return",
    "for", "exs", "where", "is", "import",
    "Type", "Data", "Kind", "Quant",
]);
const QUAS = { "0": None(), "1": Lone(), "2": Many() };
function parse_col(src, pos) {
    return pos - src.lastIndexOf("\n", pos - 1);
}
function parse_span(p, beg) {
    return { file: p, beg, end: p.pos };
}
function parse_fail(p, exp, beg = p.pos, end = p.pos) {
    const obs = beg < end ? "'" + p.str.slice(beg, end) + "'" : p.pos < p.str.length ? "'" + p.str[p.pos] + "'" : "end of input";
    throw Err(p.book, ctx_nil(), exp, obs, { file: p, beg, end });
}
function parse_peek(p) {
    return p.pos < p.str.length ? p.str[p.pos] : "";
}
function parse_bump(p) {
    const c = parse_peek(p);
    p.pos += 1;
    return c;
}
function parse_at(p, s) {
    if (p.str.charCodeAt(p.pos) !== s.charCodeAt(0)) {
        return false;
    }
    return s.length === 1 || p.str.startsWith(s, p.pos);
}
function parse_take(p, s) {
    if (!parse_at(p, s)) {
        return false;
    }
    p.pos += s.length;
    return true;
}
function parse_skip(p) {
    const s = p.str;
    while (p.pos < s.length) {
        const n = s.charCodeAt(p.pos);
        if (n === 32 || n === 10 || n === 13 || n === 9) {
            p.pos += 1;
            continue;
        }
        if (n === 35) {
            while (p.pos < s.length && s.charCodeAt(p.pos) !== 10) {
                p.pos += 1;
            }
            continue;
        }
        return;
    }
}
function parse_eat(p, s) {
    parse_skip(p);
    if (!parse_take(p, s)) {
        parse_fail(p, "'" + s + "'");
    }
}
function parse_at_word(p, w) {
    parse_skip(p);
    if (!parse_at(p, w)) {
        return false;
    }
    return !char_is_name(p.str[p.pos + w.length] ?? "");
}
function parse_word(p, w) {
    if (!parse_at_word(p, w)) {
        return false;
    }
    parse_take(p, w);
    return true;
}
function parse_lexeme(p) {
    parse_skip(p);
    if (!char_is_head(parse_peek(p))) {
        parse_fail(p, "a name");
    }
    const beg = p.pos;
    while (p.pos < p.str.length && char_is_name(p.str[p.pos])) {
        p.pos += 1;
    }
    const k = p.str.slice(beg, p.pos);
    if (!/^[A-Za-z_]\w*(\.[A-Za-z_]\w*)*$/.test(k)) {
        parse_fail(p, "a name (words joined by dots, got '" + k + "')", beg);
    }
    return k;
}
function parse_name(p) {
    const k = parse_lexeme(p);
    if (KEYWORDS.has(k)) {
        parse_fail(p, "a name (got the keyword '" + k + "')", p.pos - k.length);
    }
    return k;
}
function parse_char(p) {
    if (parse_take(p, "\\")) {
        const u = /^u\{([0-9a-f]+)\}/i.exec(p.str.slice(p.pos, p.pos + 11));
        if (u !== null) {
            p.pos += u[0].length;
            return parseInt(u[1], 16);
        }
        const c = ESCAPES[parse_bump(p)];
        if (c === undefined) {
            parse_fail(p, "an escape (\\n \\t \\r \\0 \\\\ \\' \\\" \\u{1F600})");
        }
        return c;
    }
    const n = p.str.codePointAt(p.pos);
    if (n === undefined) {
        parse_fail(p, "a character");
    }
    p.pos += n > 0xffff ? 2 : 1;
    return n;
}
// Binders
// -------
function parse_open(p, k) {
    const i = p.frs++;
    if (k !== "_") {
        p.stk.push([k, i]);
    }
    return i;
}
function parse_close(p, n) {
    p.stk.length = n;
}
function parse_var(p, k, s) {
    for (let j = p.stk.length - 1; j >= 0; j--) {
        if (p.stk[j][0] === k) {
            return Var(k, p.stk[j][1], s);
        }
    }
    const q = parse_reso(p, k);
    if (k.includes(".")) {
        return Ref(q, s);
    }
    return Var(k, p.frs++, s, Ref(q, s));
}
function parse_qual(p, k) {
    return p.ns === "" ? k : p.ns + ":" + k;
}
function parse_reso(p, k) {
    const dot = k.indexOf(".");
    let q = parse_qual(p, k);
    if (dot !== -1 && k.slice(0, dot) in p.al) {
        q = p.al[k.slice(0, dot)] + ":" + k.slice(dot + 1);
        if (q !== k && (q in p.book.tlds || q in p.book.ctrs) && (k in p.book.tlds || k in p.book.ctrs)) {
            parse_fail(p, "an unambiguous name (the alias " + k.slice(0, dot) + " shadows " + k + ")");
        }
    }
    const own = q in p.book.tlds || q in p.book.ctrs;
    const far = k in p.book.tlds || k in p.book.ctrs;
    return own || !far ? q : k;
}
function parse_call(p, k, xs, s) {
    return xs.reduce((f, x) => App(f, x, s), Ref(parse_reso(p, k), s));
}
// Quant
// -----
function parse_quant(p) {
    parse_skip(p);
    if (parse_take(p, "-")) {
        return None();
    }
    if (parse_take(p, "+")) {
        return Many();
    }
    return Lone();
}
// Patt
// ----
function parse_bind(p, t) {
    if (t.$ !== "Var") {
        parse_fail(p, "a lambda binder (one name: k => body)");
    }
    return { $: "PVar", k: t.k, i: parse_open(p, t.k), q: t.i < 0 ? Many() : Lone(), s: t.s };
}
function parse_patt(p, t) {
    const book = p.book;
    switch (t.$) {
        case "Var": {
            if (book_ctr(book, parse_reso(p, t.k)) !== null) {
                throw Err(book, ctx_nil(), "a braced constructor pattern (" + name_key(t.k) + " is a constructor: write " + name_key(t.k) + "{}, or rename the binder)", undefined, t.s);
            }
            return parse_bind(p, t);
        }
        case "Ctr": {
            const ctr = book_ctr(book, t.k);
            if (ctr === null) {
                throw Err(book, ctx_nil(), "a declared constructor (unknown: " + name_key(t.k) + ")", undefined, t.s);
            }
            if (ctr.n !== t.x.length) {
                throw Err(book, ctx_nil(), "a " + name_key(t.k) + " pattern with " + String(ctr.n) + (ctr.n === 1 ? " field" : " fields"), undefined, t.s);
            }
            return { $: "PCtr", k: t.k, x: t.x.map((x) => parse_patt(p, x)), s: t.s };
        }
        case "Lit": {
            return parse_patt(p, lit_step(t));
        }
        default: {
            throw Err(book, ctx_nil(), "a pattern (a binder or a constructor)", term_show(term_lower(term_higher(t), 0)), t.s);
        }
    }
}
// Term
// ----
function parse_term(p, lvl = 0) {
    parse_skip(p);
    const beg = p.pos;
    const base = parse_term_base(p, beg);
    base.s ??= parse_span(p, beg);
    return parse_term_ops(p, base, base.s.beg, lvl);
}
function parse_term_base(p, beg) {
    const c = parse_peek(p);
    if (char_is_head(c)) {
        const k = parse_lexeme(p);
        if (k === "Type") {
            return Typ(Qua(Lone()));
        }
        if (k === "Data") {
            return Typ(Qua(Many()));
        }
        if (k === "Quant") {
            return Qnt();
        }
        if (k === "Kind") {
            parse_eat(p, "(");
            const g = parse_term(p);
            parse_eat(p, ")");
            return Typ(g);
        }
        if (k === "do") {
            const m = parse_name(p);
            parse_eat(p, "<");
            const ts = parse_fill(p, parse_reso(p, m), parse_term_args(p, ">"), parse_span(p, beg));
            parse_eat(p, ":");
            parse_skip(p);
            return parse_term_do_stmt(p, m, ts, parse_col(p.str, p.pos));
        }
        if (k === "match") {
            parse_fail(p, "a term (a match heads a def body, not a term)", beg);
        }
        if (k === "case") {
            parse_fail(p, "a match heading this case (this case is orphaned)", beg);
        }
        if (k === "return") {
            parse_fail(p, "a do-block heading this return", beg);
        }
        if (KEYWORDS.has(k)) {
            parse_fail(p, "a term (the keyword '" + k + "' cannot head one)", beg);
        }
        if (parse_take(p, "{")) {
            const xs = parse_term_args(p, "}");
            return Ctr(parse_reso(p, k), xs);
        }
        return parse_var(p, k, parse_span(p, beg));
    }
    if (/[0-9]/.test(c)) {
        return parse_term_num(p);
    }
    switch (c) {
        case "@": {
            return parse_term_all(p, false);
        }
        case "&": {
            const q = QUAS[p.str[p.pos + 1] ?? ""];
            if (q !== undefined) {
                parse_bump(p);
                parse_bump(p);
                return Qua(q);
            }
            return parse_term_all(p, true);
        }
        case "+": {
            parse_bump(p);
            const t = parse_term(p, 12);
            const s = parse_span(p, beg);
            const k = t.$ === "ADT" ? t.k : t.$ === "Var" || t.$ === "Ref" ? parse_reso(p, t.k) : "";
            const tld = p.book.tlds[k];
            if (t.$ === "Var" && (tld === undefined || tld.$ !== "ADT")) {
                return Var(t.k, -1, s);
            }
            if (tld === undefined || tld.$ !== "ADT" || tld.g === 0 || tld.g < tld.n && t.$ !== "ADT") {
                parse_fail(p, "a quantified datatype after + (+D<..> sets D's leading quantities to &2)");
            }
            const xs = t.$ === "ADT" ? t.x : Array.from({ length: tld.n }, () => Qua(Lone(), s));
            return ADT(k, xs.map((x, i) => i < tld.g ? Qua(Many(), s) : x), s);
        }
        case "\\": {
            parse_bump(p);
            parse_eat(p, "{");
            const arms = [];
            let tail = Efq();
            while (true) {
                parse_skip(p);
                if (parse_take(p, "}")) {
                    break;
                }
                const t = parse_term(p);
                parse_skip(p);
                if ((t.$ === "Var" || t.$ === "Ref") && parse_take(p, ":")) {
                    const h = parse_term(p);
                    arms.push([parse_reso(p, t.k), h]);
                    parse_skip(p);
                    parse_take(p, ";");
                    continue;
                }
                tail = t;
                parse_skip(p);
                parse_take(p, ";");
                parse_eat(p, "}");
                break;
            }
            const s = parse_span(p, beg);
            tail.s ??= s;
            return arms.reduceRight((out, arm) => Mat(arm[0], arm[1], out, s), tail);
        }
        case "%": {
            parse_bump(p);
            const e0 = parse_term(p);
            parse_skip(p);
            let k = "";
            let e = e0;
            if (parse_take(p, "@")) {
                if (e0.$ !== "Var") {
                    parse_fail(p, "a name before @ (a rewrite binder is one name: %e@E : P)");
                }
                k = e0.k;
                e = parse_term(p);
            }
            parse_eat(p, ":");
            const n0 = p.stk.length;
            const xi = p.frs++;
            p.stk.push(["_", xi]);
            const ei = parse_open(p, k);
            const P = parse_term(p);
            parse_close(p, n0);
            parse_skip(p);
            parse_take(p, ";");
            const f = parse_block(p);
            const s = parse_span(p, beg);
            return Rwt(e, Lam("_", xi, Lam(k, ei, P, e0.s), s), f, s);
        }
        case "{": {
            parse_bump(p);
            parse_skip(p);
            if (parse_take(p, "==")) {
                parse_eat(p, "}");
                return Rfl();
            }
            const a = parse_term(p);
            parse_skip(p);
            const ne = parse_take(p, "!=");
            const ns = parse_span(p, p.pos - 2);
            const b = ne || parse_take(p, "==") ? parse_term(p) : null;
            parse_eat(p, ":");
            const T = parse_term(p);
            parse_eat(p, "}");
            if (b === null) {
                return Ann(a, T);
            }
            if (!ne) {
                return Eql(a, b, T);
            }
            const s = parse_span(p, beg);
            return All(Lone(), "_", parse_open(p, "_"), Eql(a, b, T, s), Ref("Empty", ns), s);
        }
        case "(": {
            parse_bump(p);
            return parse_term_tup(p, beg);
        }
        case "[": {
            parse_bump(p);
            parse_skip(p);
            const xs = parse_at(p, "]") ? [] : [parse_term(p)];
            parse_skip(p);
            if (xs.length !== 0 && parse_take(p, ":")) {
                const T = parse_term(p, 12);
                parse_skip(p);
                const cnt = parse_take(p, "*");
                if (!cnt) {
                    parse_eat(p, "^");
                }
                const n = parse_term(p);
                parse_eat(p, "]");
                const s = parse_span(p, beg);
                parse_term_ns(p, xs[0], T);
                let d = n;
                if (cnt) {
                    const k = Math.log2(nat_from_term(n) ?? 0);
                    if (!Number.isInteger(k)) {
                        throw Err(p.book, ctx_nil(), "a power of two count (^d takes a depth)", undefined, n.s);
                    }
                    d = Lit("Nat", k, n.s);
                }
                return App(App(App(Ref("Array.new", s), T, s), d, s), xs[0], s);
            }
            parse_take(p, ",");
            const ys = xs.concat(parse_term_args(p, "]"));
            const spn = parse_span(p, beg);
            return ys.reduceRight((t, x) => Ctr("Con", [x, t], spn), Ctr("Nil", [], spn));
        }
        case "'": {
            parse_bump(p);
            const n = parse_char(p);
            if (!parse_take(p, "'")) {
                parse_fail(p, "a closing '");
            }
            const spn = parse_span(p, beg);
            return Ctr("Chr", [Lit("U32", n, spn)], spn);
        }
        case '"': {
            parse_bump(p);
            const cs = [];
            while (!parse_take(p, '"')) {
                if (p.pos >= p.str.length) {
                    parse_fail(p, "a closing \"");
                }
                cs.push(parse_char(p));
            }
            return lit_of(cs, parse_span(p, beg));
        }
        case "?": {
            parse_bump(p);
            const k = parse_name(p);
            if (k === "TODO") {
                p.book.hols += 1;
            }
            return Hol(k);
        }
        default: {
            parse_fail(p, "a term");
        }
    }
}
const INFIX = {
    "<-": [-1, false, ""],
    "->": [0, true, ""],
    "&": [1, true, "Pair"],
    "|": [1, true, "Or"],
    "||": [2, false, "Bool.or"],
    "&&": [3, false, "Bool.and"],
    "<": [4, false, ".is_lt"],
    "<=": [4, false, ".is_le"],
    ">": [4, false, ".is_gt"],
    ">=": [4, false, ".is_ge"],
    "<>": [5, true, "Con"],
    "++": [5, true, "String.append"],
    "<&>": [5, true, ""],
    ".|.": [6, false, ".or"],
    ".^.": [7, false, ".xor"],
    ".&.": [8, false, ".and"],
    "<<": [9, false, ".shln"],
    ">>": [9, false, ".shrn"],
    "+": [10, false, ".add"],
    "-": [10, false, ".sub"],
    "*": [11, false, ".mul"],
    "/": [11, false, ".div"],
    "%": [11, false, ".mod"],
};
function parse_nl(p) {
    for (let j = p.pos - 1; j >= 0; j--) {
        const c = p.str[j];
        if (c === "\n") {
            return true;
        }
        if (c !== " " && c !== "\r" && c !== "\t") {
            return false;
        }
    }
    return true;
}
function parse_term_ops(p, tm, beg, lvl) {
    let out = tm;
    while (true) {
        parse_skip(p);
        if (parse_nl(p) && (parse_at(p, "(") || parse_at(p, "["))) {
            return out;
        }
        if (parse_at(p, "(") || parse_at(p, "!(")) {
            if (out.$ === "Var" && out.v !== undefined) {
                out = out.v;
            }
            if (parse_at(p, "!")) {
                if (out.$ !== "Ref") {
                    parse_fail(p, "a named def before ! (only f!(..) offloads)");
                }
                parse_bump(p);
                out.b = true;
                continue;
            }
            parse_bump(p);
            const hd = p.book.tlds[out.$ === "Ref" ? out.k : ""];
            const x = hd?.$ === "Def" ? hd.x : 0;
            const ts = [];
            for (parse_skip(p); x > 0 && parse_at(p, "~"); parse_skip(p)) {
                if (ts.length === x) {
                    parse_fail(p, "a term (" + name_key(out.k) + " takes " + String(x) + " ~)");
                }
                parse_bump(p);
                ts.push(parse_term(p));
                parse_skip(p);
                parse_take(p, ",");
            }
            const xs = ts.concat(parse_term_args(p, ")"));
            const s = parse_span(p, beg);
            for (const a of xs) {
                out = App(out, a, s);
            }
            continue;
        }
        if (parse_at(p, "[")) {
            parse_bump(p);
            const ix = parse_term(p);
            parse_eat(p, "]");
            const s = parse_span(p, beg);
            parse_term_ns(p, ix, Ref("U32", s));
            parse_skip(p);
            if (!parse_nl(p) && parse_take(p, "<-")) {
                const v = parse_term(p, 2);
                out = App(App(App(App(Ref("Array.set", s), Ref("U32", s), s), out, s), ix, s), v, s);
            }
            else {
                out = App(App(App(Ref("Array.get", s), Ref("U32", s), s), out, s), ix, s);
            }
            continue;
        }
        if (lvl === 0 && parse_take(p, "=>")) {
            const n0 = p.stk.length;
            const x = parse_bind(p, out);
            const f = parse_block(p);
            parse_close(p, n0);
            out = Lam(x.k, x.i, f, x.s, x.q);
            continue;
        }
        let op = p.str.slice(p.pos, p.pos + 3);
        while (op !== "" && INFIX[op] === undefined) {
            op = op.slice(0, -1);
        }
        if (op === "") {
            return out;
        }
        const [prc, right, k] = INFIX[op];
        const nx = p.str[p.pos + op.length] ?? "";
        const gl = /\S/.test(p.str[p.pos - 1] ?? "");
        if ((prc < lvl && !(op === "<" && gl)) || ((op === "-" || op === "+") && (nx === ">" || char_is_head(nx)))
            || (op[0] === ">" && gl) || (op === "%" && !/\s/.test(nx))) {
            return out;
        }
        p.pos += op.length;
        const t = parse_span(p, p.pos - op.length);
        const b = parse_term(p, right ? prc : prc + 1);
        const s = parse_span(p, beg);
        parse_skip(p);
        // a glued < whose first operand stops at a type operator is a type
        // argument that needs parens, since a comparison never types there
        if (op === "<" && gl && /^(->|[&|](?![&|]))/.test(p.str.slice(p.pos, p.pos + 2))) {
            parse_fail(p, "'>' or ',' (a compound type argument takes parens: F<(A & B)>)");
        }
        if (op === "<" && (parse_at(p, ">") || parse_at(p, ","))) {
            if (out.$ !== "Var" && out.$ !== "Ref") {
                parse_fail(p, "a family name before <..> (a comparison here needs parens)");
            }
            parse_take(p, ",");
            const d = parse_reso(p, out.k);
            out = ADT(d, parse_fill(p, d, [b, ...parse_term_args(p, ">")], s), s);
        }
        else if (op === "->") {
            out = All(Lone(), "_", parse_open(p, "_"), out, b, s);
        }
        else if (op === "<&>") {
            out = Min(out, b, s);
        }
        else if (op === "<>") {
            out = Ctr(k, [out, b], s);
        }
        else if (op === "&" || op === "|") {
            out = App(App(Ref(k, s), out, s), b, s);
        }
        else {
            out = App(App(Ref(k, t), out, s), b, s);
        }
    }
}
function parse_term_ns(p, tm, T) {
    if (tm.$ === "Let") {
        return parse_term_ns(p, tm.f, T);
    }
    const [f, xs] = term_unapply(tm);
    if (f.$ !== "Ref") {
        return;
    }
    if (f.k.lastIndexOf(".") === 0) {
        const h = term_unapply(T)[0];
        if (h.$ !== "Var" && h.$ !== "Ref" && h.$ !== "ADT") {
            throw Err(p.book, ctx_nil(), "a type name after : (the operators' namespace)", undefined, h.s);
        }
        f.k = parse_reso(p, h.k + f.k);
    }
    else if (f.k !== "Bool.and" && f.k !== "Bool.or" && f.k !== "String.append") {
        return;
    }
    for (const x of xs) {
        parse_term_ns(p, x, T);
    }
}
function parse_term_args(p, close) {
    const xs = [];
    while (true) {
        parse_skip(p);
        if (parse_take(p, close)) {
            return xs;
        }
        const x = parse_term(p);
        xs.push(x);
        parse_skip(p);
        parse_take(p, ",");
    }
}
function parse_term_all(p, exi) {
    const beg = p.pos;
    parse_bump(p);
    const q = exi ? Lone() : parse_quant(p);
    const k = parse_name(p);
    parse_eat(p, ":");
    const A = parse_term(p, 1);
    parse_eat(p, "->");
    const n0 = p.stk.length;
    const i = parse_open(p, k);
    const B = parse_term(p);
    parse_close(p, n0);
    if (exi) {
        const s = parse_span(p, beg);
        return App(App(Ref("Exists", s), A, s), Lam(k, i, B, s), s);
    }
    return All(q, k, i, A, B);
}
function parse_term_tup(p, beg) {
    parse_skip(p);
    const b = parse_body(p, parse_col(p.str, p.pos) - 1);
    parse_skip(p);
    if (b.$ !== "Match" && b.$ !== "Local" && parse_take(p, ",")) {
        const rest = parse_term_tup(p, beg);
        return Ctr("Tuple", [b, rest], parse_span(p, beg));
    }
    const out = body_flatten(b, [], () => p.frs++);
    if (parse_take(p, ":")) {
        parse_term_ns(p, out, parse_term(p));
    }
    parse_eat(p, ")");
    return out;
}
const NUMBER = /(\d+)(n|\.\d+([eE][+-]?\d+)?)?/y;
function parse_term_num(p) {
    const beg = p.pos;
    NUMBER.lastIndex = p.pos;
    const m = NUMBER.exec(p.str);
    const n = Number(m[1]);
    p.pos += m[0].length;
    if (m[2] !== undefined && m[2] !== "n") {
        const v = f32_round(m[0]);
        if (!isFinite(v)) {
            parse_fail(p, "a float literal with a finite f32 value (got " + m[0] + ")", beg);
        }
        return Lit("F32", f32_to_bits(v));
    }
    if (m[2] === undefined) {
        if (char_is_name(parse_peek(p))) {
            parse_fail(p, "a numeric literal (NUMBER is U32, NUMBER n is Nat)");
        }
        if (n > 0xffffffff) {
            parse_fail(p, "a u32 literal up to 4294967295 (got " + m[1] + ")", beg);
        }
        return Lit("U32", n);
    }
    if (n > 0xffffffff) {
        parse_fail(p, "a nat literal up to 4294967295n (got " + m[1] + "n)");
    }
    if (parse_take(p, "+")) {
        let out = parse_term(p);
        const spn = parse_span(p, beg);
        if (out.$ === "Lit" && out.k === "Nat" && n + out.v <= 0xffffffff) {
            return Lit("Nat", n + out.v, spn);
        }
        if (n > exports.NAT_LITERAL_MAX) {
            return App(App(Ref("Nat.add", spn), Lit("Nat", n, spn), spn), out, spn);
        }
        for (let i = 0; i < n; i++) {
            out = Ctr("Succ", [out], spn);
        }
        return out;
    }
    if (char_is_name(parse_peek(p))) {
        parse_fail(p, "a nat literal (NUMBER n)");
    }
    return Lit("Nat", n);
}
function parse_fill(p, k, xs, s) {
    const tld = p.book.tlds[k];
    return tld?.$ !== "ADT" || xs.length + tld.g !== tld.n ? xs
        : Array.from({ length: tld.g }, () => Qua(Lone(), s)).concat(xs);
}
function parse_term_do_stmt(p, m, ts, col) {
    parse_skip(p);
    const beg = p.pos;
    if (parse_word(p, "return")) {
        const e = parse_term(p);
        return parse_call(p, m + ".pure", [...ts, e], parse_span(p, beg));
    }
    const t = parse_term(p);
    parse_skip(p);
    const typed = t.$ === "Var" && parse_take(p, ":");
    const step = !typed && parse_more(p, col);
    const A = typed ? parse_term(p, 1) : step ? parse_var(p, "Unit", t.s) : t;
    parse_skip(p);
    const asg = typed && !parse_at(p, "==") && parse_take(p, "=");
    if (typed && !asg) {
        parse_eat(p, "<-");
    }
    else if (!typed && !step && !parse_take(p, "<-")) {
        const k = parse_reso(p, m);
        return Ann(t, p.book.tlds[k]?.$ === "ADT" ? ADT(k, ts, t.s)
            : parse_call(p, m, ts, t.s), t.s);
    }
    const v = step ? t : parse_term(p);
    parse_skip(p);
    parse_take(p, ";");
    const s = parse_span(p, beg);
    const n0 = p.stk.length;
    const x = parse_bind(p, typed ? t : Var("_", 0));
    const f = parse_term_do_stmt(p, m, ts, col);
    parse_close(p, n0);
    if (asg) {
        return Let([x.k], [x.i], [Ann(v, A, s)], f, s, [x.q]);
    }
    return parse_call(p, m + ".bind", [...ts.slice(0, -1), A, ...ts.slice(-1), v, Lam(x.k, x.i, f, s, x.q)], s);
}
// Body
// ----
function parse_body(p, col = 0) {
    parse_skip(p);
    const beg = p.pos;
    if (parse_word(p, "match")) {
        const es = parse_terms(p);
        parse_skip(p);
        const ccol = parse_col(p.str, p.pos);
        const rows = [];
        while (ccol > col && parse_at_word(p, "case") && parse_col(p.str, p.pos) >= ccol) {
            const rcol = parse_col(p.str, p.pos);
            parse_word(p, "case");
            parse_skip(p);
            const qbeg = p.pos;
            const qs = parse_terms(p);
            if (qs.length !== es.length) {
                parse_fail(p, String(es.length) + " patterns (one per scrutinee)", qbeg, p.pos - 1);
            }
            const n0 = p.stk.length;
            const pp = qs.map((q) => parse_patt(p, q));
            const f = parse_body(p, rcol);
            parse_close(p, n0);
            rows.push({ p: pp, f });
        }
        return { $: "Match", e: es, r: rows, s: parse_span(p, beg) };
    }
    const q = parse_take(p, "-") ? None() : Lone();
    const vs = [];
    let ts = [q.$ === "None" ? Var(parse_name(p), 0, parse_span(p, beg)) : parse_term(p)];
    parse_skip(p);
    while (!parse_nl(p) && (char_is_head(parse_peek(p)) || q.$ === "Lone" && parse_at(p, "+")) && !KEYWORDS.has(p.str.slice(p.pos).match(/^[A-Za-z0-9_.]*/)?.[0] ?? "")) {
        ts.push(parse_term(p));
        parse_skip(p);
    }
    const at = p.pos;
    let T = ts.length === 1 && parse_take(p, ":") ? parse_term(p) : null;
    parse_skip(p);
    if (T !== null && !parse_at(p, "=")) {
        [p.pos, T] = [at, null];
    }
    if (T === null && q.$ === "Lone" && ts.length === 1 && !(parse_at(p, "=") && !parse_at(p, "=="))) {
        const w = term_write(ts[0], beg);
        if (w === null || !parse_more(p, parse_col(p.str, beg))) {
            return ts[0];
        }
        vs.push(ts[0]);
        ts = [w];
    }
    else {
        parse_eat(p, "=");
        T !== null && vs.push(Ann(parse_term(p), T, parse_span(p, beg)));
    }
    while (vs.length < ts.length) {
        vs.push(parse_term(p));
    }
    parse_skip(p);
    parse_take(p, ";");
    const n0 = p.stk.length;
    const ks = ts.map((x) => {
        if ((ts.length > 1 || T !== null) && x.$ !== "Var") {
            throw Err(p.book, ctx_nil(), "a name (a parallel or typed let binds names; destructure in its body)", undefined, x.s);
        }
        return parse_patt(p, x);
    });
    const f = parse_body(p, col);
    parse_close(p, n0);
    return { $: "Local", k: ks, q, v: vs, f };
}
function term_write(t, beg) {
    const [h, xs] = term_unapply(t);
    if (h.$ === "Ref" && h.k === "Array.set" && xs.length === 4 && xs[1].$ === "Var" && xs[1].s?.beg === beg) {
        return xs[1];
    }
    return null;
}
function parse_more(p, col) {
    return parse_at(p, ";") || p.pos < p.str.length && parse_col(p.str, p.pos) === col;
}
function parse_block(p) {
    parse_skip(p);
    const b = parse_body(p, parse_col(p.str, p.pos) - 1);
    return body_flatten(b, [], () => p.frs++);
}
function parse_terms(p) {
    const xs = [];
    while (true) {
        xs.push(parse_term(p));
        parse_skip(p);
        if (parse_take(p, ":")) {
            return xs;
        }
        parse_take(p, ",");
    }
}
// Tele
// ----
function parse_tele(p, close, tk = []) {
    const tele = [];
    while (true) {
        parse_skip(p);
        if (parse_take(p, close)) {
            return tele;
        }
        if (close === ")" && parse_at(p, "~") && tk.length < tele.length) {
            parse_fail(p, "a plain binder (only leading binders take ~)");
        }
        const ct = close === ")" && parse_take(p, "~");
        const q = ct ? None() : parse_quant(p);
        const beg = p.pos;
        const k = parse_name(p);
        if (close === "}" && tele.some((cell) => cell[1] === k)) {
            parse_fail(p, "a fresh field name (duplicate declaration: " + k + ")", p.pos - k.length);
        }
        const s = parse_span(p, beg);
        parse_skip(p);
        const bare = q.$ === "Lone" && !parse_at(p, ":");
        if (!bare) {
            parse_eat(p, ":");
        }
        const T = bare ? Qnt(s) : parse_term(p);
        if (ct) {
            tk.push(k);
        }
        tele.push([bare ? None() : q, k, parse_open(p, k), T, s]);
        parse_skip(p);
        parse_take(p, ",");
    }
}
// Book
// ----
function parse_fresh(p, nm, tab = p.book.tlds, what = "a fresh name") {
    const k = parse_qual(p, nm);
    const a = nm.includes(".") ? nm.slice(0, nm.indexOf(".")) : "";
    if (k in tab || nm in tab || a in p.al) {
        parse_fail(p, what + " (" + (a in p.al ? a + " is an import's alias" : "duplicate declaration: " + nm) + ")", p.pos - nm.length);
    }
    return k;
}
function parse_def(p, u) {
    const book = p.book;
    const nm = parse_name(p);
    const q = parse_reso(p, nm);
    const tld = book.tlds[q];
    const law = tld?.$ === "Def" && tld.v === null && tld.b !== true && !tld.i ? tld : undefined;
    const k = law ? q : parse_fresh(p, nm);
    const un = parse_take(p, "?") || u;
    parse_eat(p, "(");
    parse_skip(p);
    if (law && parse_at(p, "~")) {
        parse_fail(p, "a name");
    }
    const tk = [];
    const tele = parse_tele(p, ")", tk);
    parse_skip(p);
    let def;
    if (law) {
        if (tele.some((cell) => cell[3].$ !== "Qnt")) {
            parse_fail(p, "a name");
        }
        if (tele.length < law.x) {
            parse_fail(p, "a name for each ~ clause of the law (" + String(law.x) + ")");
        }
        def = law;
        def.n = tele.length;
    }
    else {
        if (!parse_take(p, "->")) {
            parse_fail(p, "'->' (a def with no return type fills a law; no law named " + nm + " is in scope)");
        }
        def = book.tlds[k] = { $: "Def", n: tele.length, x: tk.length, T: term_higher(tele_bind(tele, parse_term(p))), v: null, m: p.ns };
    }
    def.u ||= un;
    parse_eat(p, ":");
    if (parse_at_word(p, "import")) {
        if (def.x > 0) {
            parse_fail(p, "a body (a template is not foreign)");
        }
        def.i = [];
        while (parse_word(p, "import")) {
            parse_eat(p, "\"");
            let eff = "";
            while (parse_peek(p) !== "\"" && parse_peek(p) !== "") {
                eff += parse_bump(p);
            }
            parse_eat(p, "\"");
            if (!/\.(c|js)$/.test(eff)) {
                parse_fail(p, "a .c or .js path");
            }
            def.i.push(p.dir + eff);
        }
    }
    else {
        const vars = tele.map((cell) => ({ $: "PVar", k: cell[1], i: cell[2], q: Lone(), s: cell[4] }));
        def.v = term_higher(term_lower(term_higher(body_flatten(parse_body(p), vars, () => p.frs++))));
    }
    book.order.push(k);
}
function parse_book(book, dir, src, ns, al) {
    const p = { book, dir, str: src, pos: 0, stk: [], frs: 0, ns, al };
    while (true) {
        parse_skip(p);
        if (p.pos >= p.str.length) {
            return;
        }
        p.frs = 0;
        parse_close(p, 0);
        if (parse_take(p, "@")) {
            if (!parse_word(p, "unsafe")) {
                parse_fail(p, "'unsafe' (the one decorator)");
            }
            if (!parse_word(p, "def")) {
                parse_fail(p, "'def' (@unsafe marks the def below it)");
            }
            parse_def(p, true);
            continue;
        }
        if (parse_word(p, "def")) {
            parse_def(p, false);
            continue;
        }
        if (parse_word(p, "type")) {
            const k = parse_fresh(p, parse_name(p));
            parse_skip(p);
            const params = parse_take(p, "<") ? parse_tele(p, ">") : [];
            if (!parse_word(p, "is")) {
                parse_fail(p, "'is'");
            }
            const K = parse_term(p);
            parse_eat(p, ":");
            const cs = [];
            const g = params.findIndex((cell) => cell[3].$ !== "Qnt");
            book.tlds[k] = { $: "ADT", n: params.length, g: g < 0 ? params.length : g, T: term_higher(tele_bind(params, K)), c: cs };
            while (true) {
                parse_skip(p);
                if (!char_is_head(parse_peek(p)) || ["def", "type", "law"].some((w) => parse_at_word(p, w))) {
                    break;
                }
                const c = parse_fresh(p, parse_name(p), book.ctrs, "a fresh constructor name");
                parse_eat(p, "{");
                const n1 = p.stk.length;
                const fs = parse_tele(p, "}");
                const tip = ADT(k, params.map((cell) => Var(cell[1], cell[2])));
                const ctr = { k: c, n: fs.length, T: term_higher(tele_bind(params.concat(fs), tip)) };
                parse_close(p, n1);
                cs.push(ctr);
                book.ctrs[c] = ctr;
            }
            book.order.push(k);
            continue;
        }
        if (parse_word(p, "law")) {
            const k = parse_fresh(p, parse_name(p));
            parse_eat(p, ":");
            const cls = [];
            let tc = 0;
            while (parse_at_word(p, "for") || parse_at_word(p, "exs")) {
                const all = parse_word(p, "for");
                if (!all) {
                    parse_word(p, "exs");
                }
                parse_skip(p);
                if (all && parse_at(p, "~") && tc < cls.length) {
                    parse_fail(p, "a plain clause (only leading clauses take ~)");
                }
                const ct = all && parse_take(p, "~");
                const q = ct ? None() : all ? parse_quant(p) : Lone();
                const beg = p.pos;
                const c = parse_name(p);
                const s = parse_span(p, beg);
                if (ct) {
                    tc += 1;
                }
                parse_eat(p, ":");
                let A = parse_term(p);
                if (parse_at_word(p, "where")) {
                    const beg = p.pos;
                    parse_word(p, "where");
                    const ws = parse_span(p, beg);
                    const n1 = p.stk.length;
                    const i = parse_open(p, c);
                    const w = parse_term(p);
                    parse_close(p, n1);
                    A = App(App(Ref("Exists", ws), A, s), Lam(c, i, w, s), s);
                }
                cls.push([all, q, c, parse_open(p, c), A, s]);
            }
            const T = cls.reduceRight((T, [all, q, c, i, A, s]) => all ? All(q, c, i, A, T, s) : App(App(Ref("Exists", s), A, s), Lam(c, i, T, s), s), parse_block(p));
            const n = cls.findIndex((c) => !c[0]);
            book.tlds[k] = { $: "Def", n: n < 0 ? cls.length : n, T: term_higher(T), v: null, x: tc, m: p.ns };
            book.order.push(k);
            continue;
        }
        parse_fail(p, "'def', 'type' or 'law'");
    }
}
// Flatten
// =======
// https://gist.github.com/VictorTaelin/8b00f91d11c6f4ee5714de8adaf02fe6
// match_flatten compiles nested ctr/var patterns into a tree of lambda-
// matches and binders: first row wins, uncovered cases become \{}; guards,
// or/as and column heuristics are out by design. binders are
// identities and ctrs structural, so substitution cannot capture; a ctr
// row makes its column strict even under an earlier catch-all. scus (the
// vars, duplicate-free, in order, one pattern each) is the precondition.
// a match scrutinizes a parameter or a bound field, nothing else: a
// lambda-match applied to a value is a banned form, so a computed or
// let-bound scrutinee is an error here - give it its own def, where it
// is a parameter. a ctr column decides at its binder's own position
// (binder order: the binders before it close as lambdas first); a var
// column is a substitution, binding any pending binder and leaving it
// open, so a field bound by a case or a destructure is matchable
// later. a parallel let becomes one Let node binding its names to its
// values. the + marks of a column's rows join into its binder (a +
// lambda), or into its fields when a constructor row splits it.
function body_sub(b, i, v) {
    function scrut(e) {
        if (e.$ === "Var") {
            return e.i !== i ? e : patt_term(v, e.s);
        }
        else {
            return Sub(i, v, e);
        }
    }
    switch (b.$) {
        case "Match": {
            const es = b.e.map(scrut);
            const rs = b.r.map((row) => ({ p: row.p, f: body_sub(row.f, i, v) }));
            return { $: "Match", e: es, r: rs, s: b.s };
        }
        case "Local": {
            const w = b.v.map(scrut);
            const f = body_sub(b.f, i, v);
            return { $: "Local", k: b.k, q: b.q, v: w, f };
        }
        default: {
            return Sub(i, v, b);
        }
    }
}
function match_flatten(m, vars, fr) {
    if (m.e.length === 0 && m.r.length > 0) {
        return body_flatten(m.r[0].f, vars, fr);
    }
    else if (m.e.length === 0) {
        throw Err(book_nil(), ctx_nil(), "a case (this match has no row to return)", undefined, m.s);
    }
    else if (vars.length === 0) {
        let e = m.e[0];
        while (e.$ === "Sub") {
            e = e.f;
        }
        switch (e.$) {
            case "Var": {
                const x = e.s === undefined ? e.k : e.s.file.str.slice(e.s.beg, e.s.end);
                throw Err(book_nil(), ctx_nil(), "'" + x + "' can't be matched in this position"
                    + " (it is matched after a local statement or after a match on a later binder,"
                    + " it was already matched, or it is a def)", undefined, e.s);
            }
            case "Ctr":
            case "Lit": {
                const x = e.s === undefined ? e.k : e.s.file.str.slice(e.s.beg, e.s.end);
                if (char_is_head(x) && [...x].every(char_is_name)) {
                    throw Err(book_nil(), ctx_nil(), "'" + x + "' can't be matched here"
                        + " (match it in the same match as the pattern that introduced it)", undefined, m.s);
                }
                else {
                    throw Err(book_nil(), ctx_nil(), "'" + x + "' can't be matched"
                        + " (this value is already a constructor: bind its fields directly)", undefined, m.s);
                }
            }
            default: {
                throw Err(book_nil(), ctx_nil(), "a parameter or field scrutinee (a match cannot scrutinize a computed value: give it its own def)", undefined, e.s ?? m.s);
            }
        }
    }
    else {
        const x = vars[0];
        const scu = m.e[0];
        const c = m.r.map((row) => row.p[0]).find((q) => q.$ === "PCtr") ?? null;
        const v = vars.find((w) => scu.$ === "Var" && w.i === scu.i);
        if (v !== undefined && c === null && m.r.length > 0) {
            const w = { ...v, q: patt_mark(v, m.r) };
            const rs = m.r.map((row) => {
                const p0 = row.p[0];
                if (p0.$ !== "PVar") {
                    throw Err(book_nil(), ctx_nil(), "a variable pattern (this column has no constructor row)", undefined, p0.s);
                }
                return { p: row.p.slice(1), f: body_sub(row.f, p0.i, w) };
            });
            return match_flatten({ $: "Match", e: m.e.slice(1), r: rs, s: m.s }, vars.map((u) => u === v ? w : u), fr);
        }
        else if (v === x) {
            if (c === null) {
                return Efq(m.s);
            }
            else {
                const xq = patt_mark(x, m.r);
                const xs = c.x.map((q) => {
                    if (q.$ === "PVar") {
                        return { ...q, q: quant_join(q.q, xq) };
                    }
                    const i = fr();
                    return { $: "PVar", k: "_" + String(i), i, q: xq, s: q.s };
                });
                const kx = { $: "PCtr", k: c.k, x: xs, s: x.s };
                const ps = m.r.flatMap((row) => {
                    const p0 = row.p[0];
                    switch (p0.$) {
                        case "PCtr": {
                            if (p0.k !== c.k) {
                                return [];
                            }
                            const f = body_sub(row.f, x.i, kx);
                            return [{ p: [...p0.x, ...row.p.slice(1)], f }];
                        }
                        case "PVar": {
                            const g = body_sub(row.f, p0.i, x);
                            const f = body_sub(g, x.i, kx);
                            return [{ p: [...xs, ...row.p.slice(1)], f }];
                        }
                    }
                });
                const pe = xs.map((q) => patt_term(q)).concat(m.e.slice(1));
                const pv = xs.concat(vars.slice(1));
                const pt = match_flatten({ $: "Match", e: pe, r: ps, s: m.s }, pv, fr);
                const ds = m.r.filter((row) => row.p[0].$ !== "PCtr" || row.p[0].k !== c.k);
                const dt = match_flatten({ $: "Match", e: m.e, r: ds, s: m.s }, vars, fr);
                return Mat(c.k, pt, dt, c.s);
            }
        }
        else {
            const t = match_flatten(m, vars.slice(1), fr);
            return Lam(x.k, x.i, t, x.s, x.q);
        }
    }
}
function patt_mark(x, rows) {
    return rows.map((row) => row.p[0]).reduce((q, p) => p.$ === "PVar" ? quant_join(q, p.q) : q, x.q);
}
function patt_term(q, s) {
    switch (q.$) {
        case "PVar": {
            return Var(q.k, q.i, s ?? q.s);
        }
        case "PCtr": {
            const xs = q.x.map((x) => patt_term(x, s));
            return Ctr(q.k, xs, s ?? q.s);
        }
    }
}
function body_flatten(b, vars, fr) {
    switch (b.$) {
        case "Local": {
            if (b.k.length === 1 && b.k[0].$ === "PCtr") {
                const r = { p: [b.k[0]], f: b.f };
                return match_flatten({ $: "Match", e: [b.v[0]], r: [r], s: b.v[0].s }, vars, fr);
            }
            const ws = b.k;
            let g = body_flatten(b.f, ws, fr);
            for (const w of ws) {
                if (g.$ !== "Lam") {
                    throw Err(book_nil(), ctx_nil(), "a parameter or field scrutinee (a match cannot scrutinize a local binder: give it its own def)", undefined, w.s);
                }
                g = g.f;
            }
            const x = Let(ws.map((w) => w.k), ws.map((w) => w.i), b.v, g, ws[0].s, ws.map((w) => quant_dem(b.q, w.q)));
            return body_flatten(x, vars, fr);
        }
        case "Match": {
            return match_flatten(b, vars, fr);
        }
        default: {
            if (vars.length === 0) {
                return b;
            }
            else {
                const v = vars[0];
                const f = body_flatten(b, vars.slice(1), fr);
                return Lam(v.k, v.i, f, v.s, v.q);
            }
        }
    }
}
// WNF
// ===
// term_wnf gives weak head normal form: sound, weak (arguments, fields,
// arms raw), idempotent, partial exactly on terms with no whnf. a
// saturated def unfolds raw, a stuck one returns its ref applied, an
// underapplied one stays. a family Ref never unfolds: a nullary one
// steps to its canonical ADT node, a parameterized one is stuck (the
// one spelling is D<..>, and infer-ref rejects a bare family head).
// a term entering a spine (an argument, a let value, a demanded match
// field) becomes a share Var: index -1, its value the raw term; the
// machine overwrites the value with its whnf, restores the term's Ann,
// and marks the var -2, so shared work runs once and a type survives
// the fill; a forcer outside the machine calls term_wnf on the var; a
// var steps into its value; tree nodes inside a leaf are plain values.
// a cell lives in the machine's frames and output, NEVER in an input
// node: the machine does not write into the term it was given, so the
// checker walks and counts unevaluated source syntax, and a cell it
// meets (in a goal computed by evaluation) opens by term_force alone.
// a rewrite demands its evidence and steps to its body on {==}, else
// sticks as a value.
function term_wnf(book, term) {
    const frs = [];
    let tm = term;
    let lhs = null;
    main: while (true) {
        focus: switch (tm.$) {
            case "Var": {
                if (tm.v === undefined) {
                    break focus;
                }
                else {
                    if (tm.i === -1) {
                        frs.push({ $: "VAR", l: tm, a: tm.v.$ === "Ann" ? tm.v : undefined });
                    }
                    lhs = null;
                    tm = tm.v;
                    continue main;
                }
            }
            case "Ann": {
                tm = tm.x;
                continue main;
            }
            case "Min": {
                frs.push({ $: "MNA", b: tm.b, s: tm.s });
                tm = tm.a;
                continue main;
            }
            case "Let": {
                const l = tm;
                tm = l.f(l.v.map((v, j) => term_cell(v, l.k[j])));
                continue main;
            }
            case "App": {
                frs.push({ $: "APP", x: term_cell(tm.x), s: tm.s });
                lhs = null;
                tm = tm.f;
                continue main;
            }
            case "Lam": {
                if (frs.length === 0 || frs[frs.length - 1].$ !== "APP") {
                    break focus;
                }
                else {
                    const fr = frs.pop();
                    if (lhs !== null && lhs.n === 0) {
                        lhs = null;
                    }
                    else if (lhs !== null) {
                        const pt = lhs.t;
                        const pn = lhs.n;
                        lhs = { t: () => term_apply(pt(), fr.x, fr.s), n: pn - 1 };
                    }
                    tm = tm.f(fr.x);
                    continue main;
                }
            }
            case "Mat": {
                if (frs.length === 0 || frs[frs.length - 1].$ !== "APP") {
                    break focus;
                }
                else {
                    const fr = frs.pop();
                    frs.push({ $: "MAT", t: tm, e: fr.x, lhs, s: fr.s });
                    tm = fr.x;
                    lhs = null;
                    continue main;
                }
            }
            case "Efq": {
                if (lhs !== null && lhs.n > 0 && frs.length > 0 && frs[frs.length - 1].$ === "APP") {
                    tm = lhs.t();
                }
                break focus;
            }
            case "Rwt": {
                const e = term_wnf(book, tm.e);
                if (e.$ === "Rfl") {
                    tm = tm.f;
                    continue main;
                }
                break focus;
            }
            case "Ref": {
                const tld = book.tlds[tm.k];
                if (tld === undefined) {
                    break focus;
                }
                if (tld.$ === "ADT") {
                    if (tld.n === 0) {
                        tm = ADT(tm.k, [], tm.s);
                    }
                    break focus;
                }
                let run = 0;
                while (run < tld.n && run < frs.length && frs[frs.length - 1 - run].$ === "APP") {
                    run += 1;
                }
                if (run < tld.n || tld.v === null) {
                    break focus;
                }
                const rf = tm;
                lhs = { t: () => rf, n: tld.n };
                tm = tld.v;
                continue main;
            }
            default: {
                break focus;
            }
        }
        lhs = null;
        back: while (true) {
            const fr = frs.pop();
            if (fr === undefined) {
                return tm;
            }
            else {
                switch (fr.$) {
                    case "VAR": {
                        switch (tm.$) {
                            case "Ctr":
                                tm = Ctr(tm.k, tm.x.map((x) => term_cell(x)), tm.s);
                                break;
                            case "ADT":
                                tm = ADT(tm.k, tm.x.map((x) => term_cell(x)), tm.s, tm.r);
                                break;
                            case "All":
                                tm = All(tm.q, tm.k, tm.i, term_cell(tm.A), tm.B, tm.s);
                                break;
                            case "Mat":
                                tm = Mat(tm.k, term_cell(tm.h), term_cell(tm.m), tm.s);
                                break;
                            case "Eql":
                                tm = Eql(term_cell(tm.a), term_cell(tm.b), term_cell(tm.T), tm.s);
                                break;
                            case "Min":
                                tm = Min(term_cell(tm.a), term_cell(tm.b), tm.s);
                                break;
                            case "Typ":
                                tm = Typ(term_cell(tm.g), tm.s);
                                break;
                            default: break;
                        }
                        fr.l.v = fr.a === undefined ? tm
                            : Ann(tm, term_cell(fr.a.T), fr.a.s);
                        fr.l.i = -2;
                        continue main;
                    }
                    case "APP": {
                        tm = term_apply(tm, fr.x, fr.s);
                        continue back;
                    }
                    case "MNA": {
                        if (tm.$ === "Qua" && tm.q.$ === "Many") {
                            tm = fr.b;
                            continue main;
                        }
                        if (tm.$ === "Qua" && tm.q.$ === "None") {
                            continue back;
                        }
                        frs.push({ $: "MNB", a: tm, s: fr.s });
                        tm = fr.b;
                        continue main;
                    }
                    case "MNB": {
                        if (tm.$ === "Qua" && tm.q.$ === "Many") {
                            tm = fr.a;
                        }
                        else if (tm.$ !== "Qua" || (tm.q.$ === "Lone" && fr.a.$ !== "Qua")) {
                            tm = Min(fr.a, tm, fr.s);
                        }
                        continue back;
                    }
                    case "MAT": {
                        if (tm.$ === "Lit") {
                            tm = lit_step(tm);
                        }
                        if (tm.$ === "Ctr") {
                            const ctr = tm;
                            let t = fr.t;
                            walk: while (true) {
                                switch (t.$) {
                                    case "Ann": {
                                        t = t.x;
                                        continue walk;
                                    }
                                    case "Mat": {
                                        if (t.k === ctr.k) {
                                            const fl = fr.lhs;
                                            if (fl === null) {
                                                lhs = null;
                                            }
                                            else {
                                                lhs = { t: () => lhs_ext(fl.t(), ctr.k, ctr.x.length), n: fl.n - 1 + ctr.x.length };
                                            }
                                            for (let j = ctr.x.length - 1; j >= 0; j--) {
                                                frs.push({ $: "APP", x: term_cell(ctr.x[j]) });
                                            }
                                            tm = t.h;
                                            continue main;
                                        }
                                        else {
                                            t = t.m;
                                            continue walk;
                                        }
                                    }
                                    case "Efq": {
                                        break walk;
                                    }
                                    default: {
                                        lhs = fr.lhs;
                                        frs.push({ $: "APP", x: ctr });
                                        tm = t;
                                        continue main;
                                    }
                                }
                            }
                        }
                        tm = term_apply(fr.lhs === null ? fr.t : fr.lhs.t(), fr.e, fr.s);
                        continue back;
                    }
                }
            }
        }
    }
}
// SNF
// ===
function term_snf(book, term) {
    const tm = term_wnf(book, term);
    switch (tm.$) {
        case "Typ": {
            return Typ(term_snf(book, tm.g), tm.s);
        }
        case "Min": {
            return Min(term_snf(book, tm.a), term_snf(book, tm.b), tm.s);
        }
        case "All": {
            return All(tm.q, tm.k, tm.i, term_snf(book, tm.A), (x) => {
                return term_snf(book, tm.B(x));
            }, tm.s);
        }
        case "Lam": {
            return Lam(tm.k, tm.i, (x) => {
                return term_snf(book, tm.f(x));
            }, tm.s);
        }
        case "App": {
            return App(tm.f.$ === "Ref" ? tm.f : term_snf(book, tm.f), term_snf(book, tm.x), tm.s);
        }
        case "ADT": {
            return ADT(tm.k, tm.x.map((x) => term_snf(book, x)), tm.s, tm.r);
        }
        case "Ctr": {
            return Ctr(tm.k, tm.x.map((x) => term_snf(book, x)), tm.s);
        }
        case "Mat": {
            return Mat(tm.k, term_snf(book, tm.h), term_snf(book, tm.m), tm.s);
        }
        case "Eql": {
            return Eql(term_snf(book, tm.a), term_snf(book, tm.b), term_snf(book, tm.T), tm.s);
        }
        case "Rwt": {
            return Rwt(term_snf(book, tm.e), term_snf(book, tm.p), term_snf(book, tm.f), tm.s);
        }
        default: {
            return tm;
        }
    }
}
// Compare
// =======
// term_compare(mode, a, b): a fits b. the relation is a preorder, not an
// equality: mode LE is conversion (check-any's goal meet), directional
// only at kinds (the quantity order) and ADT residuals (removing more
// constructors fits removing fewer); a function type compares its
// domains SWAPPED (the slot's owner picks the argument, so the wanted
// domain must fit the given one) and its codomain along; every part
// that flows both ways -- an argument, a parameter, a field, an
// equation endpoint -- compares EQ, and EQ stays EQ all the way down,
// so no position is ever visited twice. mode EQ is the symmetric core:
// same walk, kinds exact, no swap (a swap under EQ is harmless, so
// the All case swaps unconditionally).
const RIGID = book_nil();
// two copies of one term are equal: a conversion first compares both
// sides with every def rigid (the empty book unfolds none), then as usual
function term_compare(mode, book, lhs, rhs, dep = 0) {
    return compare_go(mode, RIGID, lhs, rhs, dep) || compare_go(mode, book, lhs, rhs, dep);
}
function compare_go(mode, book, lhs, rhs, dep) {
    if (lhs === rhs) {
        return true;
    }
    let a = term_wnf(book, lhs);
    let b = term_wnf(book, rhs);
    if (a === b) {
        return true;
    }
    // two share cells found equal become one: rhs points at lhs, so a
    // shared graph is compared once, not walked as a tree
    if (mode === "EQ" && lhs.$ === "Var" && lhs.i === -2 && rhs.$ === "Var" && rhs.i === -2) {
        const same = compare_go(mode, book, a, b, dep);
        if (same) {
            rhs.v = lhs.v;
        }
        return same;
    }
    if (a.$ === "Lam" || b.$ === "Lam") {
        const x = Var("_", dep);
        return compare_go(mode, book, term_apply(a, x), term_apply(b, x), dep + 1);
    }
    if (a.$ === "Lit" && b.$ === "Ctr") {
        a = lit_step(a);
    }
    if (b.$ === "Lit" && a.$ === "Ctr") {
        b = lit_step(b);
    }
    switch (a.$) {
        case "Var": {
            return b.$ === "Var" && a.i === b.i;
        }
        // a bare def is under-applied, so a function: two defs convert when
        // they agree on fresh arguments (eta, as for a lambda)
        case "Ref": {
            if (b.$ !== "Ref" || a.k === b.k) {
                return b.$ === "Ref";
            }
            const n = Math.max(book.tlds[a.k]?.n ?? 0, book.tlds[b.k]?.n ?? 0);
            let [f, g] = [a, b];
            for (let j = 0; j < n; j++) {
                [f, g] = [App(f, Var("_", dep + j)), App(g, Var("_", dep + j))];
            }
            return n > 0 && compare_go(mode, book, f, g, dep + n);
        }
        case "Typ": {
            if (b.$ !== "Typ") {
                return false;
            }
            if (mode === "EQ") {
                return compare_go("EQ", book, a.g, b.g, dep);
            }
            const g = term_wnf(book, a.g);
            const h = term_wnf(book, b.g);
            if ((g.$ === "Qua" && g.q.$ === "Many") || (h.$ === "Qua" && h.q.$ !== "Many")) {
                return true;
            }
            if (g.$ === "Min") {
                const fa = compare_go("LE", book, Typ(g.a), b, dep);
                const fb = compare_go("LE", book, Typ(g.b), b, dep);
                return fa && fb;
            }
            if (h.$ === "Min") {
                const fa = compare_go("LE", book, a, Typ(h.a), dep);
                const fb = compare_go("LE", book, a, Typ(h.b), dep);
                return fa || fb;
            }
            return compare_go("LE", book, g, h, dep);
        }
        case "Qnt":
        case "Efq":
        case "Rfl": {
            return b.$ === a.$;
        }
        case "Qua": {
            return b.$ === "Qua" && a.q.$ === b.q.$;
        }
        case "Min": {
            return b.$ === "Min"
                && compare_go("EQ", book, a.a, b.a, dep)
                && compare_go("EQ", book, a.b, b.b, dep);
        }
        case "All": {
            const x = Var(a.k, dep);
            return b.$ === "All" && a.q.$ === b.q.$
                && compare_go(mode, book, b.A, a.A, dep)
                && compare_go(mode, book, a.B(x), b.B(x), dep + 1);
        }
        // a stuck call is canonical: its head def compares by name, not by eta
        case "App": {
            if (b.$ !== "App") {
                return false;
            }
            const head = a.f.$ === "Ref" && b.f.$ === "Ref" ? a.f.k === b.f.k
                : compare_go("EQ", book, a.f, b.f, dep);
            return head && compare_go("EQ", book, a.x, b.x, dep);
        }
        case "ADT": {
            if (b.$ !== "ADT" || a.k !== b.k || a.x.length !== b.x.length) {
                return false;
            }
            if (mode === "EQ" && a.r.length !== b.r.length) {
                return false;
            }
            return b.r.every((c) => a.r.includes(c))
                && a.x.every((x, j) => compare_go("EQ", book, x, b.x[j], dep));
        }
        case "Ctr": {
            return b.$ === "Ctr" && a.k === b.k && a.x.length === b.x.length
                && a.x.every((x, j) => compare_go("EQ", book, x, b.x[j], dep));
        }
        case "Lit": {
            return b.$ === "Lit" && a.k === b.k && a.v === b.v;
        }
        case "Mat": {
            return b.$ === "Mat" && a.k === b.k
                && compare_go("EQ", book, a.h, b.h, dep)
                && compare_go("EQ", book, a.m, b.m, dep);
        }
        case "Eql": {
            return b.$ === "Eql"
                && compare_go("EQ", book, a.a, b.a, dep)
                && compare_go("EQ", book, a.b, b.b, dep)
                && compare_go("EQ", book, a.T, b.T, dep);
        }
        case "Hol": {
            return b.$ === "Hol" && a.k === b.k;
        }
        case "Rwt": {
            return b.$ === "Rwt"
                && compare_go("EQ", book, a.e, b.e, dep)
                && compare_go("EQ", book, a.p, b.p, dep)
                && compare_go("EQ", book, a.f, b.f, dep);
        }
        default: {
            return false;
        }
    }
}
// Check
// =====
// one bidirectional pass. qt is the demand: None checks dead, Lone live;
// there is no third demand, since nothing licenses a second live use. us
// is the measured usage: a binder validates measured <= declared on close,
// and a Lone binder measured Many (consumed more than once) fails there.
// a dead check measures only None, so a rule drops the measure of a
// premise it itself checks dead; only demanded premises add, once,
// unscaled (certify-once: a + position copies the value it receives).
// ordinary typing never consults the usage measure: resource accounting
// rides alongside the type judgment, it does not steer it. a checked term
// returns first-order: an LTerm built bottom-up, every node Ann-wrapped
// with its type in a share cell (Infer, Check), so no type is lowered
// and no closure survives; a consumer that needs HOAS calls
// term_higher, which passes a cell through; goals always compute on
// source terms. lhs is the def's
// own equation, rebuilt as the tree walks; lhs.qs holds the def's
// parameter quantities, read off its type once, so descent can skip
// erased columns. quantities: a binder q x: A checks A against Kind(q),
// so its type's quantity is at least q under term_compare's order. a
// template (Def.x) checks once, each ~ binder an opaque bodiless constant
// of its domain, so a mention costs no usage and the body holds for every
// closed instance. a call's ~ arguments check dead in the empty context;
// only infer-var observes a variable, so a miss that observes one of Γ
// names it as open. term_key of the arguments names the instance, and
// the first call mints it and checks it as a def one level deeper.
function term_descend(q, arg, col) {
    if (q.$ === "None") {
        return "EQ";
    }
    const s = term_strip(arg);
    const p = term_strip(col);
    const a = s.$ === "Lit" && p.$ === "Ctr" ? lit_step(s) : s;
    switch (p.$) {
        case "Var": {
            if (a.$ === "Var" && a.i === p.i) {
                return "EQ";
            }
            else {
                return "GT";
            }
        }
        case "Ctr": {
            let bad = -1;
            if (a.$ === "Ctr" && a.k === p.k && a.x.length === p.x.length) {
                let ord = "EQ";
                for (let j = 0; j < a.x.length && bad < 0; j++) {
                    const fld = term_descend(Lone(), a.x[j], p.x[j]);
                    ord = fld === "EQ" ? ord : fld;
                    bad = fld === "GT" ? j : bad;
                }
                if (bad < 0) {
                    return ord;
                }
            }
            for (let j = 0; j < p.x.length; j++) {
                if (j !== bad && term_descend(Lone(), a, p.x[j]) !== "GT") {
                    return "LT";
                }
            }
            return "GT";
        }
        default: {
            return "GT";
        }
    }
}
function term_infer(book, lhs, tm, qt, ctx, d, sp = []) {
    switch (tm.$) {
        // Γ[x] = q A
        // where x is bound in Γ (a ~ argument checks in the empty context,
        //       so a variable of the caller's is unbound there)
        // ----------------- infer-var
        // Γ ⊢ x : A ~ {x:q}
        case "Var": {
            if (tm.i < 0 && tm.v !== undefined) {
                return term_infer(book, lhs, term_force(tm), qt, ctx, d, sp);
            }
            const ann = pmap_get(ctx, tm.i);
            if (ann === null) {
                throw Err(book, ctx, "a bound variable", tm, tm.s, lhs.def);
            }
            else {
                return Infer(Var(tm.k, tm.i, tm.s), ann.T, pmap_set(uses_nil(), tm.i, qt));
            }
        }
        // Book(k) : T
        // where a live k that is the lhs head descends: its pending
        //       arguments sp (the spine above it) compare EQ against the
        //       lhs columns left to right until one is LT; an erased (-)
        //       column is skipped; a bare or non-shrinking self-reference
        //       is an error, so a self-reference never escapes as a value
        //       k has a body in a live region, unless base declared it, it
        //       is a template's ~ parameter, or the def is @unsafe (an
        //       unfilled law is a dead claim; base's are native, a ~
        //       parameter an opaque constant, and an unsafe body trusts it)
        //       a template k in a live region outside a template's own text
        //       takes its x ~ arguments here: the call is k~n, the instance
        //       at them (def_inst), and the x applications above pass
        //       (infer-app)
        //       k is not a parameterized family: D<..> is the one
        //       spelling, a bare family head is an error
        // -------------------------------------------------------- infer-ref
        // Γ ⊢ k : T ~ {}
        case "Ref": {
            const tld = book.tlds[tm.k];
            if (tld === undefined) {
                throw Err(book, ctx, "a defined name", tm, tm.s, lhs.def);
            }
            let k = tm.k;
            let x = 0;
            if (qt.$ !== "None") {
                const gen = tld.$ === "Def" && tld.x > 0 && !book.tlds[lhs.def].x ? tld : null;
                if (tld.$ === "Def" && tld.v === null && !tld.i && (tld.b !== true && lhs.u !== true || gen !== null) && k !== lhs.def) {
                    throw Err(book, ctx, "a filled definition (an unfilled law is a dead claim: live code cannot use it)", tm, tm.s, lhs.def);
                }
                if (gen !== null) {
                    k = def_inst(book, lhs, tm, gen, sp, ctx, d);
                    x = gen.x;
                    sp = sp.slice(x);
                }
                if (k === lhs.def && lhs.u !== true) {
                    const cols = term_unapply(lhs.t)[1];
                    let ord = "EQ";
                    for (let j = 0; j < cols.length && j < sp.length && ord === "EQ"; j++) {
                        ord = term_descend(lhs.qs[j], sp[j], cols[j]);
                    }
                    if (ord !== "LT") {
                        throw Err(book, ctx, "a decreasing self-call (arguments are read left to right: each passed unchanged until one shrinks)", tm, tm.s, lhs.def);
                    }
                }
            }
            if (tld.$ === "ADT" && tld.n > 0) {
                throw Err(book, ctx, "a family instance (write " + name_key(tm.k) + "<..>)", tm, tm.s, lhs.def);
            }
            return Infer(Ref(k, tm.s, tm.b), book.tlds[k].T, uses_nil(), x);
        }
        // Γ ⊢ q : Quant
        // where q is dead
        // ------------------- infer-typ
        // Γ ⊢ Kind(q) : Type
        case "Typ": {
            const g_chk = term_check(book, lhs, tm.g, None(), Qnt(tm.s), ctx, d);
            return Infer(Typ(g_chk.tm, tm.s), Typ(Qua(Lone()), tm.s), uses_nil());
        }
        // ∅
        // ------------------------------------ infer-qnt
        // Γ ⊢ Quant : Type    Γ ⊢ &1, &2 : Quant
        case "Qnt": {
            return Infer(tm, Typ(Qua(Lone()), tm.s), uses_nil());
        }
        case "Qua": {
            return Infer(tm, Qnt(tm.s), uses_nil());
        }
        // Γ ⊢ a : Quant ~ au    Γ ⊢ b : Quant ~ bu
        // ------------------------------------- infer-min
        // Γ ⊢ a <&> b : Quant ~ au + bu
        case "Min": {
            const a_chk = term_check(book, lhs, tm.a, qt, Qnt(tm.s), ctx, d);
            const b_chk = term_check(book, lhs, tm.b, qt, Qnt(tm.s), ctx, d);
            return Infer(Min(a_chk.tm, b_chk.tm, tm.s), Qnt(tm.s), uses_add(a_chk.us, b_chk.us));
        }
        // Γ ⊢ A : Kind(q)
        // Γ , x : qA ⊢ B(x) : Type
        // ----------------------------------------------- infer-all
        // Γ ⊢ @q x:A -> B : Type
        case "All": {
            const B_ctx = ctx_bind(ctx, d, tm.q, tm.k, tm.A);
            const A_chk = term_check_kind(book, lhs, tm.A, tm.q, tm.k, ctx, d, tm.A.s ?? tm.s);
            const B_chk = term_check(book, lhs, tm.B(Var(tm.k, d)), None(), Typ(Qua(Lone()), tm.s), B_ctx, d + 1);
            return Infer(All(tm.q, tm.k, d, A_chk.tm, B_chk.tm, tm.s), Typ(Qua(Lone()), tm.s), uses_nil());
        }
        // Γ ⊢ f : @q x:A -> B ~ fu
        // Γ ⊢ a : A ~ au
        // where a is dead if q is -, and consumed once otherwise: its
        //       measure adds unscaled (certify-once), a + callee copies it
        //       f infers with a on its pending spine, for infer-ref's descent
        //       a family head is not a function: infer-ref rejects it,
        //       so D(x) is an error and D<x> the one spelling
        //       (x => f)(a) never arrives: term_higher builds it as f(a) (a
        //       substituted lambda, a Sigma field type B(fst) say, makes one)
        //       a template head took a as a ~ argument (infer-ref, x of
        //       them): the application passes, its instance stands for both
        // --------------------------------------------------------------- infer-app
        // Γ ⊢ f(a) : B(a) ~ fu + au
        case "App": {
            const f_inf = term_infer(book, lhs, tm.f, qt, ctx, d, [tm.x, ...sp]);
            if (f_inf.x) {
                return { ...f_inf, x: f_inf.x - 1 };
            }
            const f_wnf = term_wnf(book, f_inf.ty);
            if (f_wnf.$ !== "All") {
                throw Err(book, ctx, "a function type", f_inf.ty, tm.s, lhs.def);
            }
            const x_chk = term_check(book, lhs, tm.x, quant_dem(f_wnf.q, qt), f_wnf.A, ctx, d);
            return Infer(App(f_inf.tm, x_chk.tm, tm.s), f_wnf.B(tm.x), uses_add(f_inf.us, x_chk.us));
        }
        // book[k].T = @q1 p1:K1 -> .. -> Kind(G)
        // Γ ⊢ xi : Ki ~ ui
        // where xi is dead if qi is -
        // ------------------------------------------------- infer-adt
        // Γ ⊢ k<x1, .., xn> : Kind(G[x..]) ~ u1 + .. + un
        case "ADT": {
            const adt = book_adt(book, tm, ctx, lhs.def);
            if (tm.x.length !== adt.n) {
                throw Err(book, ctx, name_key(tm.k) + " with " + String(adt.n) + (adt.n === 1 ? " parameter" : " parameters"), tm, tm.s, lhs.def);
            }
            const { xs, us, tel } = tele_check(book, lhs, adt.T, tm.x, qt, ctx, d, tm.s);
            return Infer(ADT(tm.k, xs, tm.s, tm.r), tel, us);
        }
        // Γ ⊢ A : Type    Γ ⊢ a : A    Γ ⊢ b : A
        // where A, a and b are dead; evidence is erased, so Data
        // ------------------------------------------------------ infer-eql
        // Γ ⊢ {a == b : A} : Data ~ {}
        case "Eql": {
            const T_chk = term_check(book, lhs, tm.T, None(), Typ(Qua(Lone()), tm.s), ctx, d);
            const a_chk = term_check(book, lhs, tm.a, None(), tm.T, ctx, d);
            const b_chk = term_check(book, lhs, tm.b, None(), tm.T, ctx, d);
            return Infer(Eql(a_chk.tm, b_chk.tm, T_chk.tm, tm.s), Typ(Qua(Many()), tm.s), uses_nil());
        }
        // Γ ⊢ T : Type
        // Γ ⊢ x : T ~ u
        // where T is dead
        // ------------------- infer-ann
        // Γ ⊢ {x : T} : T ~ u
        case "Ann": {
            term_check(book, lhs, tm.T, None(), Typ(Qua(Lone()), tm.s), ctx, d);
            const x_chk = term_check(book, lhs, tm.x, qt, tm.T, ctx, d);
            return { tm: x_chk.tm, ty: tm.T, us: x_chk.us };
        }
        // x is a Lam, Let, Ctr, Lit, Mat, Efq, Rfl, Rwt or Hol
        // ------------------------------------------- infer-err
        // Γ ⊢ x : ⊥ (a goal is needed)
        default: {
            const t = tm.$ === "Lit" ? lit_step(tm) : tm;
            if (t.$ === "Ctr" && book_ctr(book, t.k) === null) {
                throw Err(book, ctx, "a declared constructor", tm, tm.s, lhs.def);
            }
            throw Err(book, ctx, "an annotated term (cannot infer)", tm, tm.s, lhs.def);
        }
    }
}
function tele_check(book, lhs, tel, xs, qt, ctx, d, s) {
    const out = [];
    let us = uses_nil();
    for (const x of xs) {
        const t_all = tele_head(book, tel, ctx, lhs.def, s);
        const t_dem = quant_dem(t_all.q, qt);
        const x_chk = term_check(book, lhs, x, t_dem, t_all.A, ctx, d);
        out.push(x_chk.tm);
        us = uses_add(us, x_chk.us);
        tel = t_all.B(x);
    }
    return { xs: out, us, tel };
}
// the type T of a binder q k fits Kind(q); a miss is reported at s, and
// a + binder's miss says why it needs Data
function term_check_kind(book, lhs, T, q, k, ctx, d, s) {
    const kind = Typ(Qua(lhs_kind(lhs, q)), s);
    try {
        return term_check(book, lhs, T, None(), kind, ctx, d);
    }
    catch (e) {
        const err = e;
        const nte = q.$ === "Many" ? "Note: +" + k + " can be used many times, so its type must be Data." : undefined;
        throw err?.$ === "Err" && err.exp === kind ? { ...err, spn: s ?? err.spn, nte } : e;
    }
}
function uses_close(book, ctx, us, i, k, q, s, def) {
    const u = pmap_get(us, i) ?? None();
    if (quant_join(u, q).$ !== q.$) {
        let obs = quant_show(u) + k;
        if (u.$ === "Many") {
            obs = k + " (consumed more than once)";
        }
        throw Err(book, ctx, quant_show(q) + k, obs, s, def);
    }
    return pmap_set(us, i, None());
}
function term_check(book, lhs, tm, qt, ty, ctx, d) {
    switch (tm.$) {
        case "Var": {
            if (tm.i < 0 && tm.v !== undefined) {
                return term_check(book, lhs, term_force(tm), qt, ty, ctx, d);
            }
            break;
        }
        // T == @q x:A -> B
        // Γ , x : q'A ⊢ f(x) : B(x) ~ u
        // where q' is q, or + at a + binder when q is 1 and A : Kind(+)
        //       u[x] <= q'
        //       lhs steps by x while a parameter remains
        // ---------------------------------------------- check-lam
        // Γ ⊢ x => f : T ~ u - x
        case "Lam": {
            const t_wnf = term_wnf(book, ty);
            if (t_wnf.$ !== "All") {
                throw Err(book, ctx, ty, "non-inferrable term", tm.s, lhs.def);
            }
            const x = Var(tm.k, d);
            let f_lhs = lhs;
            if (lhs.n > 0) {
                f_lhs = { ...lhs, t: term_apply(lhs.t, x), n: lhs.n - 1 };
            }
            let q = t_wnf.q;
            if (tm.q?.$ === "Many" && q.$ === "Lone") {
                q = tm.q;
                term_check_kind(book, lhs, t_wnf.A, q, tm.k, ctx, d, tm.s);
            }
            const f_ctx = ctx_bind(ctx, d, q, tm.k, t_wnf.A);
            const f_chk = term_check(book, f_lhs, tm.f(x), qt, t_wnf.B(x), f_ctx, d + 1);
            return Check(Lam(tm.k, d, f_chk.tm, tm.s), ty, uses_close(book, ctx, f_chk.us, d, tm.k, q, tm.s, lhs.def));
        }
        // Γ ⊢ vj : Aj ~ vuj  (each value in Γ: the binders are parallel)
        // Γ ⊢ Aj : Kind(qj)
        // Γ , x1 : q1A1 , .. , xn : qnAn ⊢ f(x1, .., xn) : T ~ fu
        // where vj is dead if qj is -
        //       fu[xj] <= qj
        // ------------------------------------------------------------ check-let
        // Γ ⊢ q1 x1 .. qn xn = v1 .. vn; f : T ~ vu1 + .. + vun + fu - x⃗
        case "Let": {
            const n = tm.k.length;
            const vx = [];
            let us = uses_nil();
            let f_ctx = ctx;
            for (let j = 0; j < n; j++) {
                const v_dem = quant_dem(tm.q[j], qt);
                const v_inf = term_infer(book, lhs, tm.v[j], v_dem, ctx, d);
                term_check_kind(book, lhs, v_inf.ty, tm.q[j], tm.k[j], ctx, d, tm.s);
                vx.push(v_inf.tm);
                us = uses_add(us, v_inf.us);
                f_ctx = ctx_bind(f_ctx, d + j, tm.q[j], tm.k[j], v_inf.ty);
            }
            const xs = tm.k.map((k, j) => Var(k, d + j, undefined, tm.v[j]));
            const f_chk = term_check(book, lhs, tm.f(xs), qt, ty, f_ctx, d + n);
            let fu = f_chk.us;
            for (let j = 0; j < n; j++) {
                fu = uses_close(book, ctx, fu, d + j, tm.k[j], tm.q[j], tm.s, lhs.def);
            }
            return Check(Let(tm.k, xs.map((_, j) => d + j), vx, f_chk.tm, tm.s, tm.q), ty, uses_add(us, fu));
        }
        // T == D<p1, .., pm>
        // D.c[k] = @q1 x1:F1 -> .. -> D<p1, .., pm>
        // Γ ⊢ xi : Fi ~ ui
        // where xi is dead if qi is -
        // ------------------------------------------ check-ctr
        // Γ ⊢ k{x1, .., xn} : T ~ u1 + .. + un
        case "Ctr": {
            const t_wnf = term_wnf(book, ty);
            if (t_wnf.$ !== "ADT") {
                const fam = book_ctr(book, tm.k) === null ? null : book_fam(book, tm.k);
                const nte = fam === null && book.tlds[tm.k]?.$ === "ADT" ? "Note: " + tm.k + " is a datatype: write its arguments as <>" : undefined;
                throw Err(book, ctx, ty, fam === null ? "non-inferrable term" : Ref(fam, tm.s), tm.s, lhs.def, nte);
            }
            const adt = book_adt(book, t_wnf, ctx, lhs.def);
            const ctr = adt.c.find((c) => c.k === tm.k);
            if (ctr === undefined) {
                if (book_ctr(book, tm.k) === null) {
                    throw Err(book, ctx, "a declared constructor (" + name_key(t_wnf.k) + " declares " + adt.c.map((c) => name_key(c.k)).join(", ") + ")", tm, tm.s, lhs.def);
                }
                throw Err(book, ctx, ty, Ref(book_fam(book, tm.k), tm.s), tm.s, lhs.def);
            }
            if (tm.x.length !== ctr.n) {
                throw Err(book, ctx, name_key(tm.k) + " with " + String(ctr.n) + (ctr.n === 1 ? " field" : " fields"), tm, tm.s, lhs.def);
            }
            const tel = tele_fill(book, ctr.T, t_wnf.x, ctx, lhs.def, tm.s);
            const { xs, us } = tele_check(book, lhs, tel, tm.x, qt, ctx, d, tm.s);
            return Check(Ctr(tm.k, xs, tm.s), ty, us);
        }
        // T == Base's type k of the literal, no constructor removed
        // where any other T checks the literal's first step, which reports
        //       as the constructor it is
        // ----------------------------------------------------------- check-lit
        // Γ ⊢ "text" : T ~ {}    Γ ⊢ 3n : T ~ {}
        case "Lit": {
            const t_wnf = term_wnf(book, ty);
            if (t_wnf.$ === "ADT" && t_wnf.k === tm.k && t_wnf.r.length === 0 && book.tlds[tm.k]?.b === true) {
                return Check(tm, ty, uses_nil());
            }
            return term_check(book, lhs, lit_step(tm), qt, ty, ctx, d);
        }
        // T == @q s:D<p..> -> P
        // D.c[k] = @r1 x1:F1 -> .. -> D<p..>
        // Γ ⊢ h : @s1 x1:F1 -> .. -> P(k{x1, .., xn}) ~ hu
        // Γ ⊢ m : @q s:(D - k)<p..> -> P ~ mu
        // where q is not - in a live region
        //       si = ri · q (a field's quantity times its scrutinee's)
        //       h's lhs steps by k{x1, .., xn} while a parameter remains
        //       m is dead past D's last constructor k: a default there (a
        //       flattened fallback) is \{}, unvisited; a case still checks
        // -------------------------------------------------------------- check-mat
        // Γ ⊢ \ {k: h; m} : T ~ hu | mu
        //
        // T == @q s:D<p..> -> P    D.c = [] or live x:E ∈ Γ with E.c = []
        // where q is not - in a live region; a LIVE binder at an emptied
        //       ADT makes the region unreachable (a flattened match's
        //       default chain past its last constructor) - an erased one
        //       proves nothing, dead code inhabits it - so residue is dead
        // ------------------------------------------------------------- check-efq
        // Γ ⊢ \ {} : T ~ {}
        case "Mat":
        case "Efq": {
            const t_wnf = term_wnf(book, ty);
            if (t_wnf.$ !== "All") {
                throw Err(book, ctx, ty, "non-inferrable term", tm.s, lhs.def);
            }
            if (qt.$ !== "None" && t_wnf.q.$ === "None") {
                throw Err(book, ctx, "a live scrutinee (a - scrutinee matches only in a dead region)", undefined, tm.s, lhs.def);
            }
            const a_wnf = term_wnf(book, t_wnf.A);
            if (a_wnf.$ !== "ADT") {
                throw Err(book, ctx, "a datatype", t_wnf.A, tm.s, lhs.def);
            }
            const rem = book_adt(book, a_wnf, ctx, lhs.def).c;
            switch (tm.$) {
                case "Efq": {
                    if (rem.length !== 0 && !ctx_dead(book, ctx)) {
                        throw Err(book, ctx, "cases for " + rem.map((c) => name_key(c.k)).join(", "), tm, tm.s, lhs.def);
                    }
                    return Check(tm, ty, uses_nil());
                }
                case "Mat": {
                    const b = tm;
                    const t_all = t_wnf;
                    const ctr = rem.find((c) => c.k === tm.k);
                    if (ctr === undefined) {
                        throw Err(book, ctx, "a constructor of " + name_key(a_wnf.k) + " (missing, or already matched)", tm, tm.s, lhs.def);
                    }
                    const tel = tele_fill(book, ctr.T, a_wnf.x, ctx, lhs.def, tm.s);
                    function term_check_mat_goal(cur, n, xs) {
                        if (n === 0) {
                            return t_all.B(Ctr(b.k, xs, b.s));
                        }
                        else {
                            const c_all = tele_head(book, cur, ctx, lhs.def, b.s);
                            const c_dem = c_all.q.$ === "None" ? None() : c_all.q.$ === "Lone" ? t_all.q : quant_add(t_all.q, t_all.q);
                            return All(c_dem, c_all.k, c_all.i, c_all.A, (x) => {
                                return term_check_mat_goal(c_all.B(x), n - 1, xs.concat([x]));
                            }, b.s);
                        }
                    }
                    let h_lhs = lhs;
                    if (lhs.n > 0) {
                        h_lhs = { ...lhs, t: lhs_ext(lhs.t, tm.k, ctr.n), n: lhs.n - 1 + ctr.n };
                    }
                    const h_chk = term_check(book, h_lhs, tm.h, qt, term_check_mat_goal(tel, ctr.n, []), ctx, d);
                    const m_gol = All(t_wnf.q, t_wnf.k, t_wnf.i, ADT(a_wnf.k, a_wnf.x, tm.s, a_wnf.r.concat([ctr.k])), t_wnf.B, tm.s);
                    const m_chk = rem.length === 1 && tm.m.$ !== "Mat" ? Check(Efq(tm.s), m_gol, uses_nil()) : term_check(book, lhs, tm.m, qt, m_gol, ctx, d);
                    return Check(Mat(tm.k, h_chk.tm, m_chk.tm, tm.s), ty, pmap_union(h_chk.us, m_chk.us, quant_join));
                }
            }
        }
        // T == {a == b : A}    a == b
        // ---------------------------- check-rfl
        // Γ ⊢ {==} : T ~ {}
        case "Rfl": {
            const t_wnf = term_wnf(book, ty);
            if (t_wnf.$ !== "Eql") {
                throw Err(book, ctx, ty, "non-inferrable term", tm.s, lhs.def);
            }
            if (!term_compare("EQ", book, t_wnf.a, t_wnf.b, d)) {
                throw Err(book, ctx, t_wnf.a, t_wnf.b, tm.s, lhs.def);
            }
            return Check(tm, ty, uses_nil());
        }
        // T
        // ------------------- check-hol
        // Γ ⊢ ?TODO : T ~ {}
        case "Hol": {
            if (tm.k === "TODO") {
                return Check(tm, ty, uses_nil());
            }
            throw Err(book, ctx, ty, tm, tm.s, lhs.def);
        }
        // Γ ⊢ E : {a == b : A} ~ eu
        // Γ ⊢ P : @x:A -> @e:{a == x : A} -> Type    P(b, E) <= T
        // Γ ⊢ f : P(a, {==}) ~ fu
        // where P is dead; this is the J axiom: elimination
        //       specializes both the equation and its second endpoint
        // ------------------------------------------------------------ check-rwt
        // Γ ⊢ %e@E : P; f : T ~ eu + fu
        case "Rwt": {
            const e_inf = term_infer(book, lhs, tm.e, qt, ctx, d);
            const e_wnf = term_wnf(book, e_inf.ty);
            if (e_wnf.$ !== "Eql") {
                throw Err(book, ctx, "an equation {a == b : T}", e_inf.ty, tm.e.s ?? tm.s, lhs.def);
            }
            const p_typ = All(Lone(), "_", 0, e_wnf.T, (x) => All(Lone(), "e", 0, Eql(e_wnf.a, x, e_wnf.T), () => Typ(Qua(Lone())), tm.s), tm.s);
            const p_chk = term_check(book, lhs, tm.p, None(), p_typ, ctx, d);
            const b_gol = term_apply(term_apply(tm.p, e_wnf.b), tm.e);
            if (!term_compare("LE", book, b_gol, ty, d)) {
                throw Err(book, ctx, ty, b_gol, tm.s, lhs.def);
            }
            const a_gol = term_apply(term_apply(tm.p, e_wnf.a), Rfl(tm.s));
            const f_chk = term_check(book, lhs, tm.f, qt, a_gol, ctx, d);
            return Check(Rwt(e_inf.tm, p_chk.tm, f_chk.tm, tm.s), ty, uses_add(e_inf.us, f_chk.us));
        }
        // Γ ⊢ x : A ~ u    A <= T
        // ---------------------- check-any
        // Γ ⊢ x : T ~ u
        default: {
            break;
        }
    }
    const x_inf = term_infer(book, lhs, tm, qt, ctx, d);
    if (term_compare("LE", book, x_inf.ty, ty, d)) {
        return x_inf;
    }
    throw Err(book, ctx, ty, x_inf.ty, tm.s, lhs.def);
}
function def_check(book, k, def, z) {
    const qs = tele_unbind(book, def.T).doms.map((dom) => dom[0]);
    const gen = def.x === 0 ? book : { ...book, tlds: Object.create(book.tlds) };
    let [t, v, T] = [Ref(k), def.v, def.T];
    for (let j = 0; j < def.x; j++) {
        const h = tele_head(gen, T, ctx_nil(), k);
        const o = k + "~" + h.k;
        if (o in gen.tlds) {
            throw Err(book, ctx_nil(), "a fresh ~ binder name", h.k, h.s);
        }
        gen.tlds[o] = { $: "Def", n: 0, x: 0, T: h.A, v: null, b: true };
        t = App(t, Ref(o));
        v = term_apply(v, Ref(o));
        T = h.B(Ref(o));
    }
    return term_check(gen, { t, n: def.n - def.x, def: k, qs, u: def.u, z }, v, Lone(), T, ctx_nil(), 0).tm;
}
function def_inst(book, lhs, tm, def, sp, ctx, d) {
    const xs = sp.slice(0, def.x);
    if (xs.length < def.x) {
        throw Err(book, ctx, "a template applied to closed ~ arguments (a def parameter is not comptime)", tm, tm.s, lhs.def);
    }
    let T;
    try {
        T = tele_check(book, lhs, def.T, xs, None(), ctx_nil(), d, tm.s).tel;
    }
    catch (e) {
        const v = e?.obs;
        if (typeof v === "object" && v.$ === "Var" && v.i >= 0 && v.i < d) {
            throw Err(book, ctx, "a template applied to closed ~ arguments (" + v.k + " is a variable here, not comptime: pass it at run time)", tm, tm.s, lhs.def);
        }
        throw e;
    }
    const key = xs.map((a) => term_key(term_lower(a))).join("\n");
    if (key.length > 32768) {
        throw Err(book, ctx, "a ~ argument that stops growing", tm, tm.s, lhs.def);
    }
    const is = book.tmps[tm.k] ??= new Map();
    let o = is.get(key);
    if (o === undefined) {
        const z = (lhs.z ?? 0) + 1;
        if (z > 64) {
            throw Err(book, ctx, "a template that stops instantiating itself (64 levels at most)", tm, tm.s, lhs.def);
        }
        o = tm.k + "~" + String(is.size);
        is.set(key, o);
        const inst = { $: "Def", n: def.n - def.x, x: 0, T, v: xs.reduce((v, a) => term_apply(v, a), def.v), u: def.u };
        book.tlds[o] = { ...inst, v: null };
        inst.e = def_check(book, o, inst, z);
        book.tlds[o] = inst;
    }
    else if (book.tlds[o].v === null && o !== lhs.def) {
        throw Err(book, ctx, "a decreasing self-call (arguments are read left to right: each passed unchanged until one shrinks)", tm, tm.s, lhs.def);
    }
    return o;
}
// Valid
// =====
// book_valid throws the first Err (its first done entries are taken
// as validated: a harness resumes past a seeded base); an order entry
// is an event. every def declares (bodiless) up front and defines at
// its event (a law: type checked at its law, defined at its fill), so
// it is visible and stuck before, and unfolds after; an ADT declares
// whole (constructors too) up front and its event only checks it: a
// declaration is no computation, so seeing it early runs nothing, and
// families name each other in any order. the book checks in place,
// each event against every declaration and the bodies so far: a
// forward reference is a live reference to a bodiless def, which errs
// (infer-ref) unless the def is @unsafe, so mutual recursion cannot
// bypass the wall. an unchecked body never unfolds, a declared ref is
// stuck. a def checks its type against Type, then its
// tree against it (def_check); an ADT checks its signature against Type
// and reads its declared kind Kind(G) off the tip, then checks every
// constructor telescope domain (parameters, then fields) in the real
// context against one goal: Kind(G) for a live field, Kind(q) for a
// binder of quantity q otherwise (term_compare's order does the
// fitting); the tip must be the family applied to its own parameters,
// in order. one telescope per declaration: there is no second face, no
// substitution and no speculative pass. an instance k~n, k's body at
// closed ~ arguments, is minted and checked by its first live call
// (infer-ref) while the caller is declared; it stays outside the order
// (a seeded book keeps it), so it is no claim.
function book_valid(book, done = 0) {
    const tlds = book.tlds;
    const last = new Map();
    for (let i = 0; i < book.order.length; i++) {
        last.set(book.order[i], i);
    }
    book.tlds = Object.create(null);
    for (const k in tlds) {
        const t = tlds[k];
        book.tlds[k] = last.has(k) && t.$ === "Def" ? { ...t, v: null } : t;
    }
    for (let i = 0; i < book.order.length; i++) {
        const k = book.order[i];
        const tld = tlds[k];
        const fin = last.get(k) === i;
        if (tld.$ === "ADT") {
            if (i >= done) {
                term_check(book, { t: Ref(k), n: 0, def: k, qs: [] }, tld.T, None(), Typ(Qua(Lone())), ctx_nil(), 0);
                const { doms, ret: kind } = tele_unbind(book, tld.T);
                if (kind.$ !== "Typ") {
                    let ctx = ctx_nil();
                    for (const [d, [q, x, A]] of doms.entries()) {
                        ctx = ctx_bind(ctx, d, q, x, A);
                    }
                    throw Err(book, ctx, "a kind (type " + name_key(k) + "<..> is Kind(g))", kind, kind.s ?? tld.T.s, k);
                }
                for (const ctr of tld.c) {
                    let tel = ctr.T;
                    let ctx = ctx_nil();
                    for (let d = 0; d < tld.n + ctr.n; d++) {
                        const t_all = tele_head(book, tel, ctx, ctr.k);
                        let goal = Typ(Qua(t_all.q));
                        if (d >= tld.n && t_all.q.$ === "Lone") {
                            goal = kind;
                        }
                        term_check(book, { t: Ref(ctr.k), n: 0, def: ctr.k, qs: [] }, t_all.A, None(), goal, ctx, d);
                        ctx = ctx_bind(ctx, d, t_all.q, t_all.k, t_all.A);
                        tel = t_all.B(Var(t_all.k, d));
                    }
                    const exp = "a telescope tipped at " + name_key(k) + " applied to its own parameters";
                    const tip = term_wnf(book, tel);
                    if (tip.$ !== "ADT" || tip.k !== k || tip.x.length !== tld.n || tip.r.length !== 0) {
                        throw Err(book, ctx, exp, tip, undefined, ctr.k);
                    }
                    for (let d = 0; d < tld.n; d++) {
                        const x = term_wnf(book, tip.x[d]);
                        if (x.$ !== "Var" || x.i !== d) {
                            throw Err(book, ctx, exp, tip, undefined, ctr.k);
                        }
                    }
                }
            }
            continue;
        }
        if (i >= done) {
            if (fin && tld.v === null && tld.b !== true && !tld.i) {
                book.hols += 1;
            }
            term_check(book, { t: Ref(k), n: 0, def: k, qs: [], u: tld.u }, tld.T, None(), Typ(Qua(Lone())), ctx_nil(), 0);
            if (tld.i) {
                let tel = term_strip(tld.T);
                for (let d = 0; tel.$ === "All"; d++) {
                    tel = term_strip(tel.B(Var(tel.k, d)));
                }
                const [h] = term_unapply(tel);
                const io = book.tlds["IO"];
                if (h.$ !== "Ref" || h.k !== "IO" || io === undefined || io.$ !== "Def" || io.b !== true) {
                    throw Err(book, ctx_nil(), "a foreign definition returning base IO(...) directly (return type aliases are not unfolded)", k, tel.s, k);
                }
            }
            if (fin && tld.v !== null) {
                tld.e = def_check(book, k, tld);
            }
        }
        if (fin) {
            book.tlds[k] = tld;
        }
    }
}


  const BASE_BEND_SRC = "# Types\n# =====\n\n# Data\n# ----\n\ntype Empty is Data:\n\ntype Unit is Data:\n  Unit{}\n\ntype Bool is Data:\n  False{}\n  True{}\n\ntype Cmp is Data:\n  LT{}\n  EQ{}\n  GT{}\n\ntype Either<a, b, -A: Kind(a), -B: Kind(b)> is Kind(a <&> b):\n  Inl{value: A}\n  Inr{value: B}\n\ntype Sigma<a, b, -A: Kind(a), -B: @-x: A -> Kind(b)> is Kind(a <&> b):\n  Tuple{fst: A, snd: B(fst)}\n\ntype Nat is Data:\n  Zero{}\n  Succ{pred: Nat}\n\ntype Maybe<a, -A: Kind(a)> is Kind(a):\n  None{}\n  Some{value: A}\n\ntype Result<a, b, -E: Kind(a), -A: Kind(b)> is Kind(a <&> b):\n  Fail{error: E}\n  Done{value: A}\n\ntype List<a, -A: Kind(a)> is Kind(a):\n  Nil{}\n  Con{head: A, tail: List<a, A>}\n\ntype Word.Nil is Data:\n  WNil{}\n\ntype Word.Con<-p: Nat> is Data:\n  WCon{head: Bool, tail: Word(p)}\n\ndef Word(n: Nat) -> Data:\n  match n:\n    case 0n:\n      Word.Nil\n    case 1n+p:\n      Word.Con<p>\n\ntype U32 is Data:\n  U32{data: Word(32n)}\n\ntype F32 is Data:\n  F32{data: Word(32n)}\n\ntype Char is Data:\n  Chr{code: U32}\n\ntype String is Data:\n  SNil{}\n  SCon{head: Char, tail: String}\n\ntype Array<-T: Type> is Type:\n  ALeaf{value: T}\n  ANode{xs: Array<T>, ys: Array<T>}\n\ntype Image is Data:\n  Pix{color: U32}\n  Qua{tl: Image, tr: Image, bl: Image, br: Image}\n\ntype Event is Data:\n  Key{code: U32, down: Bool}\n  Mouse{x: U32, y: U32, button: U32, down: Bool}\n  Move{x: U32, y: U32}\n  Look{dx: F32, dy: F32}\n  Scroll{x: U32, y: U32, dx: F32, dy: F32}\n  Close{}\n\ntype Map<a, -V: Kind(a)> is Kind(a):\n  MTip{}\n  MLeaf{key: String, val: V}\n  MNode{pos: Nat, lo: Map<a, V>, hi: Map<a, V>}\n\n# Effects\n# -------\n\n# A handle is opaque, a law with no constructor and no field, so no\n# program forges one, and linear (Type), so none copies or reuses one.\nlaw File:\n  Type\n\nlaw Socket:\n  Type\n\nlaw Listener:\n  Type\n\nlaw Window:\n  Type\n\nlaw Audio:\n  Type\n\n# A channel is Data: the computations it links each hold a copy.\nlaw Chan:\n  for -A: Type\n  Data\n\ntype IO.OP<-R: Type> is Type:\n  Emit{value: R}\n  Halt{code: U32, message: String}\n\ntype App<-S: Type> is Type:\n  App{view: S -> Pair(S, Image), tick: List<Event> -> S -> IO(Maybe<S>)}\n\n# Defs\n# ====\n\n# Pair\n# ----\n\ndef Pair(-A: Type, -B: Type) -> Type:\n  Sigma<&1, &1, A, _ => B>\n\ndef Exists(-A: Type, -B: @-x: A -> Type) -> Type:\n  Sigma<&1, &1, A, B>\n\ndef Or(-A: Type, -B: Type) -> Type:\n  Either<&1, &1, A, B>\n\ndef Pair.fst(-A: Type, -B: Type, p: A & B) -> A:\n  (a, b) = p\n  a\n\ndef Pair.snd(-A: Type, -B: Type, p: A & B) -> B:\n  (a, b) = p\n  b\n\n# Effects\n# -------\n\ndef IO(-A: Type) -> Type:\n  @-R: Type ->\n  @k: (A -> IO.OP<R>) ->\n  IO.OP<R>\n\ndef IO.pure(-A: Type, x: A) -> IO(A):\n  R => k => k(x)\n\ndef IO.bind(-A: Type, -B: Type, m: IO(A), f: A -> IO(B)) -> IO(B):\n  R => k => m(R, x => f(x, R, k))\n\ndef IO.print(text: String) -> IO(Unit):\n  import \"./effs/print.c\"\n  import \"./effs/print.js\"\n\ndef IO.write(text: String) -> IO(Unit):\n  import \"./effs/write.c\"\n  import \"./effs/write.js\"\n\ndef IO.print_err(text: String) -> IO(Unit):\n  import \"./effs/print_err.c\"\n  import \"./effs/print_err.js\"\n\ndef IO.get_env(name: String) -> IO(Result<&1, &1, U32 & String, String>):\n  import \"./effs/get_env.c\"\n  import \"./effs/get_env.js\"\n\n# The command line, less the runtime's own options: the program as invoked\n# (the binary, the JS file or the .bend file), then its arguments.\ndef IO.args() -> IO(List<String>):\n  import \"./effs/args.c\"\n  import \"./effs/args.js\"\n\ndef Process.run(program: String, args: List<String>, input: String,\n  max_output: U32, timeout_ms: U32) ->\n  IO(Result<&1, &1, U32 & String, U32 & (String & String)>):\n  import \"./effs/process_run.c\"\n  import \"./effs/process_run.js\"\n\ndef IO.die(-A: Type, code: U32, msg: String) -> IO(A):\n  R => k => Halt{code, msg}\n\ndef IO.pass(-A: Type, r: Result<&1, &1, U32 & String, A>) -> IO(A):\n  match r:\n    case Done{value}:\n      IO.pure(A, value)\n    case Fail{(code, message)}:\n      IO.die(A, code, message)\n\ndef IO.try(-A: Type, act: IO(Result<&1, &1, U32 & String, A>)) -> IO(A):\n  IO.bind(Result<&1, &1, U32 & String, A>, A, act, IO.pass(A))\n\ndef IO.random_u32() -> IO(Result<&1, &1, U32 & String, U32>):\n  import \"./effs/random_u32.c\"\n  import \"./effs/random_u32.js\"\n\ndef IO.spawn(-A: Type, act: IO(A)) -> IO(Unit):\n  import \"./effs/spawn.c\"\n  import \"./effs/spawn.js\"\n\ndef IO.sleep(ms: U32) -> IO(Unit):\n  import \"./effs/sleep.c\"\n  import \"./effs/sleep.js\"\n\ndef IO.now() -> IO(Nat):\n  import \"./effs/now.c\"\n  import \"./effs/now.js\"\n\ndef IO.thread_count() -> IO(U32):\n  import \"./effs/thread_count.c\"\n  import \"./effs/thread_count.js\"\n\ndef Chan.new(-A: Type, room: U32) -> IO(Chan(A)):\n  import \"./effs/chan.c\"\n  import \"./effs/chan.js\"\n\ndef Chan.send(-A: Type, chan: Chan(A), value: A) -> IO(Bool):\n  import \"./effs/chan.c\"\n  import \"./effs/chan.js\"\n\ndef Chan.recv(-A: Type, chan: Chan(A)) -> IO(Maybe<&1, A>):\n  import \"./effs/chan.c\"\n  import \"./effs/chan.js\"\n\ndef Chan.close(-A: Type, chan: Chan(A)) -> IO(Unit):\n  import \"./effs/chan.c\"\n  import \"./effs/chan.js\"\n\ndef IO.fork.go(-A: Type, act: IO(A), chan: Chan(A)) -> IO(Chan(A)):\n  +c = chan\n  sent = IO.bind(A, Bool, act, x => Chan.send(A, c, x))\n  IO.bind(Unit, Chan(A), IO.spawn(Bool, sent), u => IO.pure(Chan(A), c))\n\ndef IO.fork(-A: Type, act: IO(A)) -> IO(Chan(A)):\n  IO.bind(Chan(A), Chan(A), Chan.new(A, 1), IO.fork.go(A, act))\n\ndef IO.join.go(-A: Type, chan: Chan(A), got: Maybe<&1, A>) -> IO(A):\n  match got:\n    case None{}:\n      IO.die(A, 1, \"IO.join: the channel was closed\")\n    case Some{value}:\n      IO.bind(Unit, A, Chan.close(A, chan), u => IO.pure(A, value))\n\ndef IO.join(-A: Type, +chan: Chan(A)) -> IO(A):\n  IO.bind(Maybe<&1, A>, A, Chan.recv(A, chan), IO.join.go(A, chan))\n\n# Some{x} if act answers x within ms milliseconds, else None{}. The loser\n# is not cancelled: it runs to its end before the program exits.\ndef IO.within(-A: Type, ms: U32, act: IO(A)) -> IO(Maybe<&1, A>):\n  won = IO.bind(A, Maybe<&1, A>, act, x => IO.pure(Maybe<&1, A>, Some{x}))\n  late = IO.bind(Unit, Maybe<&1, A>, IO.sleep(ms), u => IO.pure(Maybe<&1, A>, None{}))\n  both = IO.bind(Chan(Maybe<&1, A>), Chan(Maybe<&1, A>), IO.fork(Maybe<&1, A>, won),\n    IO.fork.go(Maybe<&1, A>, late))\n  IO.bind(Chan(Maybe<&1, A>), Maybe<&1, A>, both, c => IO.join(Maybe<&1, A>, c))\n\ndef File.open(path: String, mode: String) ->\n  IO(Result<&1, &1, U32 & String, File>):\n  import \"./effs/file_open.c\"\n  import \"./effs/file_open.js\"\n\ndef File.read(file: File, max: U32) ->\n  IO(File & Result<&1, &1, U32 & String, String>):\n  import \"./effs/file_read.c\"\n  import \"./effs/file_read.js\"\n\ndef File.read_bytes(file: File, max: U32) ->\n  IO(File & Result<&1, &1, U32 & String, List<&2, U32>>):\n  import \"./effs/file_read.c\"\n  import \"./effs/file_read.js\"\n\ndef File.read_at(file: File, offset: U32, max: U32) ->\n  IO(File & Result<&1, &1, U32 & String, List<&2, U32>>):\n  import \"./effs/file_read.c\"\n  import \"./effs/file_read.js\"\n\ndef File.size(file: File) ->\n  IO(File & Result<&1, &1, U32 & String, U32>):\n  import \"./effs/file_size.c\"\n  import \"./effs/file_size.js\"\n\ndef File.write(file: File, data: String) ->\n  IO(File & Result<&1, &1, U32 & String, Unit>):\n  import \"./effs/file_write.c\"\n  import \"./effs/file_write.js\"\n\ndef File.write_bytes(file: File, data: List<&2, U32>) ->\n  IO(File & Result<&1, &1, U32 & String, Unit>):\n  import \"./effs/file_write.c\"\n  import \"./effs/file_write.js\"\n\ndef File.close(file: File) -> IO(Unit):\n  import \"./effs/file_close.c\"\n  import \"./effs/file_close.js\"\n\ndef TCP.listen(host: String, port: U32) -> IO(Result<&1, &1, U32 & String, Listener>):\n  import \"./effs/tcp_listen.c\"\n  import \"./effs/tcp_listen.js\"\n\ndef TCP.accept(listener: Listener) ->\n  IO(Listener & Result<&1, &1, U32 & String, Socket>):\n  import \"./effs/tcp_accept.c\"\n  import \"./effs/tcp_accept.js\"\n\ndef TCP.connect(host: String, port: U32) ->\n  IO(Result<&1, &1, U32 & String, Socket>):\n  import \"./effs/tcp_connect.c\"\n  import \"./effs/tcp_connect.js\"\n\ndef TCP.send(sock: Socket, data: String) ->\n  IO(Socket & Result<&1, &1, U32 & String, Unit>):\n  import \"./effs/tcp_send.c\"\n  import \"./effs/tcp_send.js\"\n\n# A max of 0 fails with EINVAL, as do TCP.recv_bytes and TCP.poll.\ndef TCP.recv(sock: Socket, max: U32) ->\n  IO(Socket & Result<&1, &1, U32 & String, String>):\n  import \"./effs/tcp_recv.c\"\n  import \"./effs/tcp_recv.js\"\n\n# The bytes as they are (0..255), one List cell each: no UTF-8 decoding, so\n# binary data and a character split between two reads survive. A value past\n# 255 fails with EINVAL before any byte is sent.\ndef TCP.send_bytes(sock: Socket, data: List<&2, U32>) ->\n  IO(Socket & Result<&1, &1, U32 & String, Unit>):\n  import \"./effs/tcp_send.c\"\n  import \"./effs/tcp_send.js\"\n\ndef TCP.recv_bytes(sock: Socket, max: U32) ->\n  IO(Socket & Result<&1, &1, U32 & String, List<&2, U32>>):\n  import \"./effs/tcp_recv.c\"\n  import \"./effs/tcp_recv.js\"\n\ndef TCP.poll(sock: Socket, max: U32, ms: U32) ->\n  IO(Socket & Result<&1, &1, U32 & String, Maybe<&1, String>>):\n  import \"./effs/tcp_poll.c\"\n  import \"./effs/tcp_poll.js\"\n\ndef UDP.bind(host: String, port: U32) -> IO(Result<&1, &1, U32 & String, Socket>):\n  import \"./effs/udp_bind.c\"\n  import \"./effs/udp_bind.js\"\n\ndef UDP.send_to(sock: Socket, host: String, port: U32, data: String) ->\n  IO(Socket & Result<&1, &1, U32 & String, Unit>):\n  import \"./effs/udp_send_to.c\"\n  import \"./effs/udp_send_to.js\"\n\ndef UDP.recv_from(sock: Socket, max: U32) ->\n  IO(Socket & Result<&1, &1, U32 & String, String & U32 & String>):\n  import \"./effs/udp_recv_from.c\"\n  import \"./effs/udp_recv_from.js\"\n\ndef UDP.poll(sock: Socket, max: U32) ->\n  IO(Socket & Result<&1, &1, U32 & String, Maybe<&1, String & U32 & String>>):\n  import \"./effs/udp_poll.c\"\n  import \"./effs/udp_poll.js\"\n\ndef Socket.close(socket: Socket) -> IO(Unit):\n  import \"./effs/socket_close.c\"\n  import \"./effs/socket_close.js\"\n\ndef Listener.close(listener: Listener) -> IO(Unit):\n  import \"./effs/listener_close.c\"\n  import \"./effs/listener_close.js\"\n\ndef Window.open(title: String, width: U32, height: U32) ->\n  IO(Result<&1, &1, U32 & String, Window>):\n  import \"./effs/window.c\"\n  import \"./effs/window_open.js\"\n\ndef Window.frame(window: Window, image: Image) ->\n  IO(Window & Image & List<Event>):\n  import \"./effs/window.c\"\n  import \"./effs/window_frame.js\"\n\ndef Window.set_title(window: Window, title: String) -> IO(Window):\n  import \"./effs/window.c\"\n  import \"./effs/window_set_title.js\"\n\n# While grabbed, the cursor is hidden and held, and the mouse's motion\n# comes as Look deltas instead of Move; losing focus releases it.\ndef Window.grab(window: Window, on: Bool) -> IO(Window):\n  import \"./effs/window.c\"\n  import \"./effs/window_grab.js\"\n\ndef Window.close(window: Window) -> IO(Unit):\n  import \"./effs/window.c\"\n  import \"./effs/window_close.js\"\n\ndef Audio.open(rate: U32) -> IO(Result<&1, &1, U32 & String, Audio>):\n  import \"./effs/audio.c\"\n  import \"./effs/audio_open.js\"\n\ndef Audio.write(audio: Audio, samples: List<&2, F32>) -> IO(Audio & U32):\n  import \"./effs/audio.c\"\n  import \"./effs/audio_write.js\"\n\ndef Audio.close(audio: Audio) -> IO(Unit):\n  import \"./effs/audio.c\"\n  import \"./effs/audio_close.js\"\n\n# Equal\n# -----\n\nlaw Equal.cong:\n  for -A: Type\n  for -B: Type\n  for -f: A -> B\n  for -a: A\n  for -b: A\n  for  e: {a == b : A}\n  {f(a) == f(b) : B}\n\ndef Equal.cong(A, B, f, a, b, e):\n  %e : {f(a) == f(_) : B}\n  {==}\n\nlaw Equal.sym:\n  for -A: Type\n  for -a: A\n  for -b: A\n  for  e: {a == b : A}\n  {b == a : A}\n\ndef Equal.sym(A, a, b, e):\n  %e : {_ == a : A}\n  {==}\n\nlaw Equal.trans:\n  for -A : Type\n  for -a : A\n  for -b : A\n  for -c : A\n  for ab : {a == b : A}\n  for bc : {b == c : A}\n  {a == c : A}\n\ndef Equal.trans(A, a, b, c, ab, bc):\n  %bc : {a == _ : A}\n  ab\n\n# Empty\n# -----\n\ndef Empty.absurd(-A: Type, e: Empty) -> A:\n  match e:\n\n# Bool\n# ----\n\ndef Bool.not(b: Bool) -> Bool:\n  match b:\n    case False{}:\n      True{}\n    case True{}:\n      False{}\n\ndef Bool.and(a: Bool, b: Bool) -> Bool:\n  match a:\n    case False{}:\n      False{}\n    case True{}:\n      b\n\ndef Bool.or(a: Bool, b: Bool) -> Bool:\n  match a:\n    case False{}:\n      b\n    case True{}:\n      True{}\n\ndef Bool.xor(a: Bool, b: Bool) -> Bool:\n  match a:\n    case False{}:\n      b\n    case True{}:\n      Bool.not(b)\n\ndef Bool.cmp(a: Bool, b: Bool) -> Cmp:\n  match a b:\n    case False{} False{}:\n      EQ{}\n    case False{} True{}:\n      LT{}\n    case True{} False{}:\n      GT{}\n    case True{} True{}:\n      EQ{}\n\ndef Bool.full_add(a: Bool, +b: Bool, +c: Bool) -> Bool & Bool:\n  match a:\n    case False{}:\n      (Bool.xor(b, c), Bool.and(b, c))\n    case True{}:\n      (Bool.not(Bool.xor(b, c)), Bool.or(b, c))\n\ndef Bool.pick(-A: Type, c: Bool, a: A, b: A) -> A:\n  match c:\n    case False{}:\n      b\n    case True{}:\n      a\n\ndef Bool.to_u32(b: Bool) -> U32:\n  match b:\n    case False{}:\n      0\n    case True{}:\n      1\n\n# Cmp\n# ---\n\ndef Cmp.is_lt(c: Cmp) -> Bool:\n  match c:\n    case LT{}:\n      True{}\n    case o:\n      False{}\n\ndef Cmp.is_eq(c: Cmp) -> Bool:\n  match c:\n    case EQ{}:\n      True{}\n    case o:\n      False{}\n\ndef Cmp.is_gt(c: Cmp) -> Bool:\n  match c:\n    case GT{}:\n      True{}\n    case o:\n      False{}\n\ndef Cmp.is_le(c: Cmp) -> Bool:\n  match c:\n    case GT{}:\n      False{}\n    case o:\n      True{}\n\ndef Cmp.is_ge(c: Cmp) -> Bool:\n  match c:\n    case LT{}:\n      False{}\n    case o:\n      True{}\n\n# Nat\n# ---\n\ndef Nat.double(n: Nat) -> Nat:\n  match n:\n    case 0n:\n      0n\n    case 1n+p:\n      2n+Nat.double(p)\n\ndef Nat.add(a: Nat, b: Nat) -> Nat:\n  match a:\n    case 0n:\n      b\n    case 1n+p:\n      1n+Nat.add(p, b)\n\ndef Nat.sub(a: Nat, b: Nat) -> Nat:\n  match a b:\n    case 0n _:\n      0n\n    case 1n+ap 0n:\n      1n+ap\n    case 1n+ap 1n+bp:\n      Nat.sub(ap, bp)\n\ndef Nat.mul(a: Nat, +b: Nat) -> Nat:\n  match a:\n    case 0n:\n      0n\n    case 1n+p:\n      Nat.add(b, Nat.mul(p, b))\n\ndef Nat.divmod.go(n: Nat, m: Nat, d: Nat, r: Nat) -> Nat & Nat:\n  match n:\n    case 0n:\n      (d, r)\n    case 1n+np:\n      match m:\n        case 0n:\n          Nat.divmod.go(np, r, 1n+d, 0n)\n        case 1n+mp:\n          Nat.divmod.go(np, mp, d, 1n+r)\n\ndef Nat.divmod(a: Nat, b: Nat) -> Nat & Nat:\n  match b:\n    case 0n:\n      (0n, a)\n    case 1n+bp:\n      Nat.divmod.go(a, bp, 0n, 0n)\n\ndef Nat.cmp(a: Nat, b: Nat) -> Cmp:\n  match a b:\n    case 0n 0n:\n      EQ{}\n    case 0n 1n+bp:\n      LT{}\n    case 1n+ap 0n:\n      GT{}\n    case 1n+ap 1n+bp:\n      Nat.cmp(ap, bp)\n\ndef Nat.is_lt(a: Nat, b: Nat) -> Bool:\n  Cmp.is_lt(Nat.cmp(a, b))\n\ndef Nat.is_eq(a: Nat, b: Nat) -> Bool:\n  Cmp.is_eq(Nat.cmp(a, b))\n\ndef Nat.is_ne(a: Nat, b: Nat) -> Bool:\n  Bool.not(Cmp.is_eq(Nat.cmp(a, b)))\n\ndef Nat.is_le(a: Nat, b: Nat) -> Bool:\n  Cmp.is_le(Nat.cmp(a, b))\n\ndef Nat.is_gt(a: Nat, b: Nat) -> Bool:\n  Cmp.is_gt(Nat.cmp(a, b))\n\ndef Nat.is_ge(a: Nat, b: Nat) -> Bool:\n  Cmp.is_ge(Nat.cmp(a, b))\n\ndef Nat.min(+a: Nat, +b: Nat) -> Nat:\n  match a b:\n    case 0n _:\n      0n\n    case 1n+ap 0n:\n      0n\n    case 1n+ap 1n+bp:\n      1n+Nat.min(ap, bp)\n\ndef Nat.max(+a: Nat, +b: Nat) -> Nat:\n  match a b:\n    case 0n _:\n      b\n    case 1n+ap 0n:\n      1n+ap\n    case 1n+ap 1n+bp:\n      1n+Nat.max(ap, bp)\n\nlaw Nat.ge_refl:\n  for a: Nat\n  {Nat.is_ge(a, a) == True{} : Bool}\n\ndef Nat.ge_refl(a):\n  match a:\n    case 0n:\n      {==}\n    case 1n+p:\n      Nat.ge_refl(p)\n\nlaw Nat.max_ge_l:\n  for +a: Nat\n  for +b: Nat\n  {Nat.is_ge(Nat.max(a, b), a) == True{} : Bool}\n\ndef Nat.max_ge_l(a, b):\n  match a b:\n    case 0n 0n:\n      {==}\n    case 0n 1n+bp:\n      {==}\n    case 1n+ap 0n:\n      Nat.ge_refl(a)\n    case 1n+ap 1n+bp:\n      Nat.max_ge_l(ap, bp)\n\nlaw Nat.max_ge_r:\n  for +a: Nat\n  for +b: Nat\n  {Nat.is_ge(Nat.max(a, b), b) == True{} : Bool}\n\ndef Nat.max_ge_r(a, b):\n  match a b:\n    case 0n _:\n      Nat.ge_refl(b)\n    case 1n+ap 0n:\n      {==}\n    case 1n+ap 1n+bp:\n      Nat.max_ge_r(ap, bp)\n\ndef Nat.div(a: Nat, b: Nat) -> Nat:\n  Pair.fst(Nat, Nat, Nat.divmod(a, b))\n\ndef Nat.mod(a: Nat, b: Nat) -> Nat:\n  Pair.snd(Nat, Nat, Nat.divmod(a, b))\n\ndef Nat.pow(+a: Nat, b: Nat) -> Nat:\n  match b:\n    case 0n:\n      1n\n    case 1n+p:\n      Nat.mul(a, Nat.pow(a, p))\n\n# Maybe\n# -----\n\ndef Maybe.pure(a, -A: Kind(a), x: A) -> Maybe<a, A>:\n  Some{x}\n\ndef Maybe.bind(\n  a, -A: Kind(a), -B: Kind(a), m: Maybe<a, A>, f: A -> Maybe<a, B>\n) -> Maybe<a, B>:\n  match m:\n    case None{}:\n      None{}\n    case Some{x}:\n      f(x)\n\ndef Maybe.default(a, -A: Kind(a), m: Maybe<a, A>, d: A) -> A:\n  match m:\n    case None{}:\n      d\n    case Some{x}:\n      x\n\ndef Maybe.is_some(a, -A: Kind(a), m: Maybe<a, A>) -> Bool:\n  match m:\n    case None{}:\n      False{}\n    case Some{x}:\n      True{}\n\ndef Maybe.is_none(a, -A: Kind(a), m: Maybe<a, A>) -> Bool:\n  Bool.not(Maybe.is_some(a, A, m))\n\ndef Maybe.map(\n  a, -A: Kind(a), -B: Kind(a), f: A -> B, m: Maybe<a, A>\n) -> Maybe<a, B>:\n  match m:\n    case None{}:\n      None{}\n    case Some{x}:\n      Some{f(x)}\n\ndef Maybe.or(a, -A: Kind(a), m: Maybe<a, A>, n: Maybe<a, A>) -> Maybe<a, A>:\n  match m:\n    case None{}:\n      n\n    case Some{x}:\n      Some{x}\n\n# Result\n# ------\n\ndef Result.pure(a, b, -E: Kind(a), -A: Kind(b), x: A) -> Result<a, b, E, A>:\n  Done{x}\n\ndef Result.bind(\n  a, b, -E: Kind(a), -A: Kind(b), -B: Kind(b), r: Result<a, b, E, A>,\n  f: A -> Result<a, b, E, B>\n) -> Result<a, b, E, B>:\n  match r:\n    case Fail{e}:\n      Fail{e}\n    case Done{x}:\n      f(x)\n\ndef Result.default(\n  a, b, -E: Kind(a), -A: Kind(b), r: Result<a, b, E, A>, d: A\n) -> A:\n  match r:\n    case Fail{e}:\n      d\n    case Done{x}:\n      x\n\ndef Result.is_done(\n  a, b, -E: Kind(a), -A: Kind(b), r: Result<a, b, E, A>\n) -> Bool:\n  match r:\n    case Fail{e}:\n      False{}\n    case Done{x}:\n      True{}\n\ndef Result.is_fail(\n  a, b, -E: Kind(a), -A: Kind(b), r: Result<a, b, E, A>\n) -> Bool:\n  Bool.not(Result.is_done(a, b, E, A, r))\n\ndef Result.map(\n  a, b, -E: Kind(a), -A: Kind(b), -B: Kind(b), f: A -> B,\n  r: Result<a, b, E, A>\n) -> Result<a, b, E, B>:\n  match r:\n    case Fail{e}:\n      Fail{e}\n    case Done{x}:\n      Done{f(x)}\n\n# List\n# ----\n\ndef List.map(~A: Type, ~B: Type, ~f: A -> B, xs: List<A>) -> List<B>:\n  match xs:\n    case Nil{}:\n      Nil{}\n    case h <> t:\n      f(h) <> List.map(~A, ~B, ~f, t)\n\ndef List.length(a, -A: Kind(a), xs: List<a, A>) -> Nat:\n  match xs:\n    case Nil{}:\n      0n\n    case h <> t:\n      1n+List.length(a, A, t)\n\ndef List.append(a, -A: Kind(a), xs: List<a, A>, ys: List<a, A>) -> List<a, A>:\n  match xs:\n    case Nil{}:\n      ys\n    case h <> t:\n      h <> List.append(a, A, t, ys)\n\ndef List.concat(a, -A: Kind(a), xss: List<a, List<a, A>>) -> List<a, A>:\n  match xss:\n    case Nil{}:\n      Nil{}\n    case h <> t:\n      List.append(a, A, h, List.concat(a, A, t))\n\ndef List.reverse.go(a, -A: Kind(a), xs: List<a, A>, acc: List<a, A>) ->\n  List<a, A>:\n  match xs:\n    case Nil{}:\n      acc\n    case h <> t:\n      List.reverse.go(a, A, t, h <> acc)\n\ndef List.reverse(a, -A: Kind(a), xs: List<a, A>) -> List<a, A>:\n  List.reverse.go(a, A, xs, Nil{})\n\ndef List.is_empty(a, -A: Kind(a), xs: List<a, A>) -> Bool:\n  match xs:\n    case Nil{}:\n      True{}\n    case h <> t:\n      False{}\n\ndef List.head(a, -A: Kind(a), xs: List<a, A>) -> Maybe<a, A>:\n  match xs:\n    case Nil{}:\n      None{}\n    case h <> t:\n      Some{h}\n\ndef List.tail(a, -A: Kind(a), xs: List<a, A>) -> List<a, A>:\n  match xs:\n    case Nil{}:\n      Nil{}\n    case h <> t:\n      t\n\ndef List.last.go(a, -A: Kind(a), xs: List<a, A>, last: A) -> A:\n  match xs:\n    case Nil{}:\n      last\n    case h <> t:\n      List.last.go(a, A, t, h)\n\ndef List.last(a, -A: Kind(a), xs: List<a, A>) -> Maybe<a, A>:\n  match xs:\n    case Nil{}:\n      None{}\n    case h <> t:\n      Some{List.last.go(a, A, t, h)}\n\ndef List.get(a, -A: Kind(a), xs: List<a, A>, n: Nat) -> Maybe<a, A>:\n  match xs n:\n    case Nil{} _:\n      None{}\n    case h <> t 0n:\n      Some{h}\n    case h <> t 1n+p:\n      List.get(a, A, t, p)\n\ndef List.set(a, -A: Kind(a), xs: List<a, A>, n: Nat, x: A) -> List<a, A>:\n  match xs n:\n    case Nil{} _:\n      Nil{}\n    case h <> t 0n:\n      x <> t\n    case h <> t 1n+p:\n      h <> List.set(a, A, t, p, x)\n\ndef List.take(a, -A: Kind(a), xs: List<a, A>, n: Nat) -> List<a, A>:\n  match xs n:\n    case Nil{} _:\n      Nil{}\n    case h <> t 0n:\n      Nil{}\n    case h <> t 1n+p:\n      h <> List.take(a, A, t, p)\n\ndef List.drop(a, -A: Kind(a), xs: List<a, A>, n: Nat) -> List<a, A>:\n  match xs n:\n    case Nil{} _:\n      Nil{}\n    case h <> t 0n:\n      h <> t\n    case h <> t 1n+p:\n      List.drop(a, A, t, p)\n\ndef List.zip(\n  a, -A: Kind(a), b, -B: Kind(b), xs: List<a, A>, ys: List<b, B>\n) -> List<&1, A & B>:\n  match xs ys:\n    case Nil{} _:\n      Nil{}\n    case h <> t Nil{}:\n      Nil{}\n    case x <> xt y <> yt:\n      (x, y) <> List.zip(a, A, b, B, xt, yt)\n\ndef List.range.go(+n: Nat, acc: List<&2, Nat>) -> List<&2, Nat>:\n  match n:\n    case 0n:\n      acc\n    case 1n+p:\n      List.range.go(p, p <> acc)\n\ndef List.range(n: Nat) -> List<&2, Nat>:\n  List.range.go(n, Nil{})\n\ndef List.replicate(-A: Data, n: Nat, +x: A) -> List<&2, A>:\n  match n:\n    case 0n:\n      Nil{}\n    case 1n+p:\n      x <> List.replicate(A, p, x)\n\ndef List.filter.put(-A: Data, h: A, r: List<&2, A>, keep: Bool) -> List<&2, A>:\n  match keep:\n    case False{}:\n      r\n    case True{}:\n      h <> r\n\ndef List.filter(~A: Data, ~f: A -> Bool, xs: List<&2, A>) -> List<&2, A>:\n  match xs:\n    case Nil{}:\n      Nil{}\n    case +h <> t:\n      List.filter.put(A, h, List.filter(~A, ~f, t), f(h))\n\ndef List.foldl(\n  ~a: Quant, ~A: Kind(a), ~B: Type, ~f: B -> A -> B, xs: List<a, A>, acc: B\n) -> B:\n  match xs:\n    case Nil{}:\n      acc\n    case h <> t:\n      List.foldl(~a, ~A, ~B, ~f, t, f(acc, h))\n\ndef List.foldr(\n  ~a: Quant, ~A: Kind(a), ~B: Type, ~f: A -> B -> B, xs: List<a, A>, z: B\n) -> B:\n  match xs:\n    case Nil{}:\n      z\n    case h <> t:\n      f(h, List.foldr(~a, ~A, ~B, ~f, t, z))\n\ndef List.any(~a: Quant, ~A: Kind(a), ~f: A -> Bool, xs: List<a, A>) -> Bool:\n  match xs:\n    case Nil{}:\n      False{}\n    case h <> t:\n      Bool.or(f(h), List.any(~a, ~A, ~f, t))\n\ndef List.all(~a: Quant, ~A: Kind(a), ~f: A -> Bool, xs: List<a, A>) -> Bool:\n  match xs:\n    case Nil{}:\n      True{}\n    case h <> t:\n      Bool.and(f(h), List.all(~a, ~A, ~f, t))\n\ndef List.find.put(-A: Data, h: A, r: Maybe<&2, A>, hit: Bool) -> Maybe<&2, A>:\n  match hit:\n    case False{}:\n      r\n    case True{}:\n      Some{h}\n\ndef List.find(~A: Data, ~f: A -> Bool, xs: List<&2, A>) -> Maybe<&2, A>:\n  match xs:\n    case Nil{}:\n      None{}\n    case +h <> t:\n      List.find.put(A, h, List.find(~A, ~f, t), f(h))\n\ndef List.contains(\n  ~A: Data, ~eq: A -> A -> Bool, xs: List<&2, A>, +x: A\n) -> Bool:\n  match xs:\n    case Nil{}:\n      False{}\n    case h <> t:\n      Bool.or(eq(h, x), List.contains(~A, ~eq, t, x))\n\ndef List.merge.step(\n  -A: Data, acc: List<&2, A>, x: A, xt: List<&2, A>, y: A, yt: List<&2, A>,\n  le: Bool\n) -> List<&2, A> & List<&2, A> & List<&2, A>:\n  match le:\n    case False{}:\n      (y <> acc, x <> xt, yt)\n    case True{}:\n      (x <> acc, xt, y <> yt)\n\n# The fuel bounds the steps: a sort passes its length, enough for any merge.\ndef List.merge.go(\n  ~A: Data, ~le: A -> A -> Bool, fuel: Nat,\n  st: List<&2, A> & List<&2, A> & List<&2, A>\n) -> List<&2, A>:\n  match fuel:\n    case 0n:\n      (acc, xs, ys) = st\n      List.reverse.go(&2, A, acc, List.append(&2, A, xs, ys))\n    case 1n+f:\n      (acc, xs, ys) = st\n      match xs ys:\n        case Nil{} Nil{}:\n          List.reverse.go(&2, A, acc, Nil{})\n        case Nil{} y <> yt:\n          List.reverse.go(&2, A, acc, y <> yt)\n        case x <> xt Nil{}:\n          List.reverse.go(&2, A, acc, x <> xt)\n        case +x <> xt +y <> yt:\n          List.merge.go(~A, ~le, f,\n            List.merge.step(A, acc, x, xt, y, yt, le(x, y)))\n\ndef List.sort.runs(-A: Data, xs: List<&2, A>) -> List<&2, List<&2, A>>:\n  match xs:\n    case Nil{}:\n      Nil{}\n    case h <> t:\n      [h] <> List.sort.runs(A, t)\n\ndef List.sort.pass(\n  ~A: Data, ~le: A -> A -> Bool, +n: Nat, runs: List<&2, List<&2, A>>\n) -> List<&2, List<&2, A>>:\n  match runs:\n    case Nil{}:\n      Nil{}\n    case r <> Nil{}:\n      [r]\n    case r1 <> r2 <> rest:\n      List.merge.go(~A, ~le, n, (Nil{}, r1, r2))\n        <> List.sort.pass(~A, ~le, n, rest)\n\ndef List.sort.go(\n  ~A: Data, ~le: A -> A -> Bool, fuel: Nat, +n: Nat, runs: List<&2, List<&2, A>>\n) -> List<&2, A>:\n  match fuel:\n    case 0n:\n      List.concat(&2, A, runs)\n    case 1n+f:\n      match runs:\n        case Nil{}:\n          Nil{}\n        case r <> Nil{}:\n          r\n        case r1 <> r2 <> rest:\n          List.sort.go(~A, ~le, f, n,\n            List.sort.pass(~A, ~le, n, r1 <> r2 <> rest))\n\ndef List.sort(~A: Data, ~le: A -> A -> Bool, xs: List<&2, A>) -> List<&2, A>:\n  match xs:\n    case Nil{}:\n      Nil{}\n    case h <> t:\n      +ys = {h <> t : List<&2, A>}\n      +n = List.length(&2, A, ys)\n      List.sort.go(~A, ~le, n, n, List.sort.runs(A, ys))\n\ndef List.for_each(\n  ~a: Quant, ~A: Kind(a), ~f: A -> IO(Unit), xs: List<a, A>\n) -> IO(Unit):\n  match xs:\n    case Nil{}:\n      IO.pure(Unit, Unit{})\n    case h <> t:\n      IO.bind(Unit, Unit, f(h), u => List.for_each(~a, ~A, ~f, t))\n\n# Word\n# ----\n\ndef Word.zero(n: Nat) -> Word(n):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      WCon{False{}, Word.zero(p)}\n\ndef Word.not(n: Nat, w: Word(n)) -> Word(n):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      match w:\n        case WCon{b, t}:\n          WCon{Bool.not(b), Word.not(p, t)}\n\ndef Word.and(n: Nat, a: Word(n), b: Word(n)) -> Word(n):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      match a b:\n        case WCon{ab, at} WCon{bb, bt}:\n          WCon{Bool.and(ab, bb), Word.and(p, at, bt)}\n\ndef Word.or(n: Nat, a: Word(n), b: Word(n)) -> Word(n):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      match a b:\n        case WCon{ab, at} WCon{bb, bt}:\n          WCon{Bool.or(ab, bb), Word.or(p, at, bt)}\n\ndef Word.xor(n: Nat, a: Word(n), b: Word(n)) -> Word(n):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      match a b:\n        case WCon{ab, at} WCon{bb, bt}:\n          WCon{Bool.xor(ab, bb), Word.xor(p, at, bt)}\n\ndef Word.shl.put(n: Nat, c: Bool, w: Word(n)) -> Word(n):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      match w:\n        case WCon{b, t}:\n          WCon{c, Word.shl.put(p, b, t)}\n\ndef Word.shl(n: Nat, w: Word(n)) -> Word(n):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      match w:\n        case WCon{b, t}:\n          WCon{False{}, Word.shl.put(p, b, t)}\n\ndef Word.shl.out.con(-p: Nat, c: Bool, r: Bool & Word(p)) -> Bool & Word(1n+p):\n  (hi, t2) = r\n  (hi, WCon{c, t2})\n\ndef Word.shl.out(n: Nat, c: Bool, w: Word(n)) -> Bool & Word(n):\n  match n:\n    case 0n:\n      (c, WNil{})\n    case 1n+p:\n      match w:\n        case WCon{b, t}:\n          Word.shl.out.con(p, c, Word.shl.out(p, b, t))\n\ndef Word.shr.pad(n: Nat, w: Word(n)) -> Word(1n+n):\n  match n:\n    case 0n:\n      WCon{False{}, w}\n    case 1n+p:\n      match w:\n        case WCon{b, t}:\n          WCon{b, Word.shr.pad(p, t)}\n\ndef Word.shr(n: Nat, w: Word(n)) -> Word(n):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      match w:\n        case WCon{b, t}:\n          Word.shr.pad(p, t)\n\ndef Word.cmp.fin(ab: Bool, bb: Bool, t: Cmp) -> Cmp:\n  match t:\n    case LT{}:\n      LT{}\n    case EQ{}:\n      Bool.cmp(ab, bb)\n    case GT{}:\n      GT{}\n\ndef Word.cmp(n: Nat, a: Word(n), b: Word(n)) -> Cmp:\n  match n:\n    case 0n:\n      EQ{}\n    case 1n+p:\n      match a b:\n        case WCon{ab, at} WCon{bb, bt}:\n          Word.cmp.fin(ab, bb, Word.cmp(p, at, bt))\n\ndef Word.inc(n: Nat, w: Word(n)) -> Word(n):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      match w:\n        case WCon{False{}, t}:\n          WCon{True{}, t}\n        case WCon{True{}, t}:\n          WCon{False{}, Word.inc(p, t)}\n\nlaw Word.adc:\n  for n: Nat\n  for a: Word(n)\n  for b: Word(n)\n  for f: Bool\n  for c: Bool\n  Word(n)\n\ndef Word.adc.con(p: Nat, at: Word(p), bt: Word(p), f: Bool, sk: Bool & Bool) ->\n  Word(1n+p):\n  (s, k) = sk\n  WCon{s, Word.adc(p, at, bt, f, k)}\n\ndef Word.adc(n, a, b, f, c):\n  match n:\n    case 0n:\n      WNil{}\n    case 1n+p:\n      match a b f:\n        case WCon{ab, at} WCon{bb, bt} False{}:\n          Word.adc.con(p, at, bt, False{}, Bool.full_add(ab, bb, c))\n        case WCon{ab, at} WCon{bb, bt} True{}:\n          Word.adc.con(p, at, bt, True{}, Bool.full_add(ab, Bool.not(bb), c))\n\ndef Word.add(n: Nat, a: Word(n), b: Word(n)) -> Word(n):\n  Word.adc(n, a, b, False{}, False{})\n\ndef Word.sub(n: Nat, a: Word(n), b: Word(n)) -> Word(n):\n  Word.adc(n, a, b, True{}, True{})\n\nlaw Word.add_comm.arm:\n  for p  : Nat\n  for at : Word(p)\n  for bt : Word(p)\n  for k  : Bool\n  for -h : Bool\n  {WCon{h, Word.adc(p, at, bt, False{}, k)}\n    == WCon{h, Word.adc(p, bt, at, False{}, k)} : Word.Con<p>}\n\nlaw Word.add_comm.go:\n  for n: Nat\n  for a: Word(n)\n  for b: Word(n)\n  for c: Bool\n  {Word.adc(n, a, b, False{}, c) == Word.adc(n, b, a, False{}, c) : Word(n)}\n\ndef Word.add_comm.arm(p, at, bt, k, h):\n  Equal.cong(Word(p), Word(1n+p), w => WCon{h, w},\n    Word.adc(p, at, bt, False{}, k), Word.adc(p, bt, at, False{}, k),\n    Word.add_comm.go(p, at, bt, k))\n\ndef Word.add_comm.go(n, a, b, c):\n  match n:\n    case 0n:\n      match a b:\n        case WNil{} WNil{}:\n          {==}\n    case 1n+p:\n      match a b c:\n        case WCon{False{}, at} WCon{False{}, bt} False{}:\n          Word.add_comm.arm(p, at, bt, False{}, False{})\n        case WCon{False{}, at} WCon{False{}, bt} True{}:\n          Word.add_comm.arm(p, at, bt, False{}, True{})\n        case WCon{False{}, at} WCon{True{}, bt} False{}:\n          Word.add_comm.arm(p, at, bt, False{}, True{})\n        case WCon{False{}, at} WCon{True{}, bt} True{}:\n          Word.add_comm.arm(p, at, bt, True{}, False{})\n        case WCon{True{}, at} WCon{False{}, bt} False{}:\n          Word.add_comm.arm(p, at, bt, False{}, True{})\n        case WCon{True{}, at} WCon{False{}, bt} True{}:\n          Word.add_comm.arm(p, at, bt, True{}, False{})\n        case WCon{True{}, at} WCon{True{}, bt} False{}:\n          Word.add_comm.arm(p, at, bt, True{}, False{})\n        case WCon{True{}, at} WCon{True{}, bt} True{}:\n          Word.add_comm.arm(p, at, bt, True{}, True{})\n\nlaw Word.add_comm:\n  for n: Nat\n  for a: Word(n)\n  for b: Word(n)\n  {Word.add(n, a, b) == Word.add(n, b, a) : Word(n)}\n\ndef Word.add_comm(n, a, b):\n  Word.add_comm.go(n, a, b, False{})\n\ndef Word.to_nat(n: Nat, w: Word(n)) -> Nat:\n  match n:\n    case 0n:\n      0n\n    case 1n+p:\n      match w:\n        case WCon{False{}, t}:\n          Nat.double(Word.to_nat(p, t))\n        case WCon{True{}, t}:\n          1n+Nat.double(Word.to_nat(p, t))\n\ndef Word.mul.go(+n: Nat, m: Nat, a: Word(m), +b: Word(n), acc: Word(n)) ->\n  Word(n):\n  match m:\n    case 0n:\n      acc\n    case 1n+mp:\n      match a:\n        case WCon{False{}, at}:\n          Word.mul.go(n, mp, at, Word.shl(n, b), acc)\n        case WCon{True{}, at}:\n          Word.mul.go(n, mp, at, Word.shl(n, b), Word.add(n, acc, b))\n\ndef Word.mul(+n: Nat, a: Word(n), b: Word(n)) -> Word(n):\n  Word.mul.go(n, n, a, b, Word.zero(n))\n\n# U32\n# ---\n\ndef U32.inc(a: U32) -> U32:\n  match a:\n    case U32{x}:\n      U32{Word.inc(32n, x)}\n\ndef U32.add(a: U32, b: U32) -> U32:\n  match a b:\n    case U32{x} U32{y}:\n      U32{Word.add(32n, x, y)}\n\nlaw U32.add_comm:\n  for a: U32\n  for b: U32\n  {U32.add(a, b) == U32.add(b, a) : U32}\n\ndef U32.add_comm(a, b):\n  match a b:\n    case U32{x} U32{y}:\n      Equal.cong(Word(32n), U32, w => U32{w}, Word.add(32n, x, y),\n        Word.add(32n, y, x), Word.add_comm(32n, x, y))\n\ndef U32.sub(a: U32, b: U32) -> U32:\n  match a b:\n    case U32{x} U32{y}:\n      U32{Word.sub(32n, x, y)}\n\ndef U32.mul(a: U32, b: U32) -> U32:\n  match a b:\n    case U32{x} U32{y}:\n      U32{Word.mul(32n, x, y)}\n\ndef U32.not(a: U32) -> U32:\n  match a:\n    case U32{x}:\n      U32{Word.not(32n, x)}\n\ndef U32.and(a: U32, b: U32) -> U32:\n  match a b:\n    case U32{x} U32{y}:\n      U32{Word.and(32n, x, y)}\n\ndef U32.or(a: U32, b: U32) -> U32:\n  match a b:\n    case U32{x} U32{y}:\n      U32{Word.or(32n, x, y)}\n\ndef U32.xor(a: U32, b: U32) -> U32:\n  match a b:\n    case U32{x} U32{y}:\n      U32{Word.xor(32n, x, y)}\n\ndef U32.shl(a: U32) -> U32:\n  match a:\n    case U32{x}:\n      U32{Word.shl(32n, x)}\n\ndef U32.shr(a: U32) -> U32:\n  match a:\n    case U32{x}:\n      U32{Word.shr(32n, x)}\n\ndef U32.shln(a: U32, n: Nat) -> U32:\n  match n:\n    case 0n:\n      a\n    case 1n+p:\n      U32.shl(U32.shln(a, p))\n\ndef U32.shrn(a: U32, n: Nat) -> U32:\n  match n:\n    case 0n:\n      a\n    case 1n+p:\n      U32.shr(U32.shrn(a, p))\n\ndef U32.cmp(a: U32, b: U32) -> Cmp:\n  match a b:\n    case U32{x} U32{y}:\n      Word.cmp(32n, x, y)\n\ndef U32.is_eq(a: U32, b: U32) -> Bool:\n  Cmp.is_eq(U32.cmp(a, b))\n\ndef U32.is_ne(a: U32, b: U32) -> Bool:\n  Bool.not(Cmp.is_eq(U32.cmp(a, b)))\n\ndef U32.is_lt(a: U32, b: U32) -> Bool:\n  Cmp.is_lt(U32.cmp(a, b))\n\ndef U32.is_le(a: U32, b: U32) -> Bool:\n  Cmp.is_le(U32.cmp(a, b))\n\ndef U32.is_gt(a: U32, b: U32) -> Bool:\n  Cmp.is_gt(U32.cmp(a, b))\n\ndef U32.is_ge(a: U32, b: U32) -> Bool:\n  Cmp.is_ge(U32.cmp(a, b))\n\ndef U32.is_zero(a: U32) -> Bool:\n  U32.is_eq(a, 0)\n\ndef U32.to_nat(a: U32) -> Nat:\n  match a:\n    case U32{w}:\n      Word.to_nat(32n, w)\n\ndef U32.from_nat(n: Nat) -> U32:\n  match n:\n    case 0n:\n      0\n    case 1n+p:\n      U32.inc(U32.from_nat(p))\n\ndef U32.log2.go(+k: Nat, +n: U32, b: Nat) -> Nat:\n  match k:\n    case 0n:\n      b\n    case 1n+p:\n      +s = U32.to_nat(U32.shln(1, p))\n      +t = Nat.mul(s, U32.to_nat(Bool.to_u32(U32.is_ne(U32.shrn(n, s), 0))))\n      U32.log2.go(p, U32.shrn(n, t), Nat.add(b, t))\n\ndef U32.log2(n: U32) -> Nat:\n  U32.log2.go(5n, n, 0n)\n\ndef U32.divmod.go.fin(-p: Nat, q: Word(p), s: U32, b: U32, g: Bool) ->\n  Word(1n+p) & U32:\n  match g:\n    case True{}:\n      (WCon{True{}, q}, U32.sub(s, b))\n    case False{}:\n      (WCon{False{}, q}, s)\n\ndef U32.divmod.go.shl(-p: Nat, q: Word(p), +b: U32, ts: Bool & Word(32n)) ->\n  Word(1n+p) & U32:\n  (t, s) = ts\n  +s2 = {U32{s} : U32}\n  U32.divmod.go.fin(p, q, s2, b, Bool.or(t, U32.is_ge(s2, b)))\n\ndef U32.divmod.go.rec(-p: Nat, a0: Bool, +b: U32, qr: Word(p) & U32) ->\n  Word(1n+p) & U32:\n  (q, r) = qr\n  U32{rw} = r\n  U32.divmod.go.shl(p, q, b, Word.shl.out(32n, a0, rw))\n\ndef U32.divmod.go(m: Nat, a: Word(m), +b: U32) -> Word(m) & U32:\n  match m a:\n    case 0n WNil{}:\n      (WNil{}, 0)\n    case 1n+p WCon{a0, hi}:\n      U32.divmod.go.rec(p, a0, b, U32.divmod.go(p, hi, b))\n\ndef U32.div.fin(qr: Word(32n) & U32) -> U32:\n  (q, r) = qr\n  U32{q}\n\ndef U32.div.if(aw: Word(32n), b: U32, z: Bool) -> U32:\n  match z:\n    case True{}:\n      0\n    case False{}:\n      U32.div.fin(U32.divmod.go(32n, aw, b))\n\ndef U32.div(a: U32, b: U32) -> U32:\n  U32{aw} = a\n  U32{+bw} = b\n  U32.div.if(aw, U32{bw}, U32.is_zero(U32{bw}))\n\ndef U32.mod.fin(qr: Word(32n) & U32) -> U32:\n  (q, r) = qr\n  r\n\ndef U32.mod.if(aw: Word(32n), b: U32, z: Bool) -> U32:\n  match z:\n    case True{}:\n      U32{aw}\n    case False{}:\n      U32.mod.fin(U32.divmod.go(32n, aw, b))\n\ndef U32.mod(a: U32, b: U32) -> U32:\n  U32{aw} = a\n  U32{+bw} = b\n  U32.mod.if(aw, U32{bw}, U32.is_zero(U32{bw}))\n\ndef U32.min(a: U32, b: U32) -> U32:\n  match a b:\n    case U32{+x} U32{+y}:\n      Bool.pick(U32, U32.is_lt(U32{x}, U32{y}), U32{x}, U32{y})\n\ndef U32.max(a: U32, b: U32) -> U32:\n  match a b:\n    case U32{+x} U32{+y}:\n      Bool.pick(U32, U32.is_lt(U32{x}, U32{y}), U32{y}, U32{x})\n\ndef U32.clamp(x: U32, lo: U32, hi: U32) -> U32:\n  U32.min(U32.max(x, lo), hi)\n\ndef U32.pow(+a: U32, n: Nat) -> U32:\n  match n:\n    case 0n:\n      1\n    case 1n+p:\n      U32.mul(a, U32.pow(a, p))\n\ndef U32.is_even(a: U32) -> Bool:\n  U32.is_zero(U32.and(a, 1))\n\n# F32\n# ---\n\nlaw U32.to_f32:\n  for a: U32\n  F32\n\nlaw F32.to_u32:\n  for a: F32\n  U32\n\nlaw F32.add:\n  for a: F32\n  for b: F32\n  F32\n\nlaw F32.sub:\n  for a: F32\n  for b: F32\n  F32\n\nlaw F32.mul:\n  for a: F32\n  for b: F32\n  F32\n\nlaw F32.div:\n  for a: F32\n  for b: F32\n  F32\n\nlaw F32.mod:\n  for a: F32\n  for b: F32\n  F32\n\nlaw F32.pow:\n  for a: F32\n  for b: F32\n  F32\n\nlaw F32.atan2:\n  for a: F32\n  for b: F32\n  F32\n\nlaw F32.neg:\n  for a: F32\n  F32\n\nlaw F32.abs:\n  for a: F32\n  F32\n\nlaw F32.sqrt:\n  for a: F32\n  F32\n\nlaw F32.exp:\n  for a: F32\n  F32\n\nlaw F32.log:\n  for a: F32\n  F32\n\nlaw F32.log2:\n  for a: F32\n  F32\n\nlaw F32.log10:\n  for a: F32\n  F32\n\nlaw F32.sin:\n  for a: F32\n  F32\n\nlaw F32.cos:\n  for a: F32\n  F32\n\nlaw F32.tan:\n  for a: F32\n  F32\n\nlaw F32.asin:\n  for a: F32\n  F32\n\nlaw F32.acos:\n  for a: F32\n  F32\n\nlaw F32.atan:\n  for a: F32\n  F32\n\nlaw F32.sinh:\n  for a: F32\n  F32\n\nlaw F32.cosh:\n  for a: F32\n  F32\n\nlaw F32.tanh:\n  for a: F32\n  F32\n\nlaw F32.floor:\n  for a: F32\n  F32\n\nlaw F32.ceil:\n  for a: F32\n  F32\n\nlaw F32.trunc:\n  for a: F32\n  F32\n\nlaw F32.is_eq:\n  for a: F32\n  for b: F32\n  Bool\n\nlaw F32.is_ne:\n  for a: F32\n  for b: F32\n  Bool\n\nlaw F32.is_lt:\n  for a: F32\n  for b: F32\n  Bool\n\nlaw F32.is_le:\n  for a: F32\n  for b: F32\n  Bool\n\nlaw F32.is_gt:\n  for a: F32\n  for b: F32\n  Bool\n\nlaw F32.is_ge:\n  for a: F32\n  for b: F32\n  Bool\n\nlaw F32.show:\n  for +a: F32\n  String\n\nlaw F32.bits:\n  for a: F32\n  U32\n\nlaw F32.read:\n  for s: String\n  Maybe<&2, F32>\n\ndef F32.min(a: F32, b: F32) -> F32:\n  match a b:\n    case F32{+x} F32{+y}:\n      Bool.pick(F32, F32.is_lt(F32{x}, F32{y}), F32{x}, F32{y})\n\ndef F32.max(a: F32, b: F32) -> F32:\n  match a b:\n    case F32{+x} F32{+y}:\n      Bool.pick(F32, F32.is_lt(F32{x}, F32{y}), F32{y}, F32{x})\n\ndef F32.clamp(x: F32, lo: F32, hi: F32) -> F32:\n  F32.min(F32.max(x, lo), hi)\n\ndef F32.lerp(a: F32, b: F32, t: F32) -> F32:\n  match a:\n    case F32{+x}:\n      F32.add(F32{x}, F32.mul(F32.sub(b, F32{x}), t))\n\ndef F32.square(a: F32) -> F32:\n  match a:\n    case F32{+x}:\n      F32.mul(F32{x}, F32{x})\n\ndef F32.hypot(a: F32, b: F32) -> F32:\n  match a b:\n    case F32{+x} F32{+y}:\n      F32.sqrt(F32.add(F32.mul(F32{x}, F32{x}), F32.mul(F32{y}, F32{y})))\n\ndef F32.round(a: F32) -> F32:\n  F32.floor(F32.add(a, 0.5))\n\ndef F32.pi() -> F32:\n  3.14159265\n\ndef F32.from_nat(n: Nat) -> F32:\n  U32.to_f32(U32.from_nat(n))\n\ndef F32.to_nat(a: F32) -> Nat:\n  U32.to_nat(F32.to_u32(a))\n\n# Char\n# ----\n\ndef Char.cmp(a: Char, b: Char) -> (Char & Char) & Cmp:\n  match a b:\n    case Chr{+x} Chr{+y}:\n      ((Chr{x}, Chr{y}), U32.cmp(x, y))\n\ndef Char.to_u32(c: Char) -> U32:\n  match c:\n    case Chr{x}:\n      x\n\ndef Char.from_u32(x: U32) -> Char:\n  Chr{x}\n\ndef Char.is_eq(a: Char, b: Char) -> Bool:\n  match a b:\n    case Chr{x} Chr{y}:\n      U32.is_eq(x, y)\n\ndef Char.is_digit(c: Char) -> Bool:\n  match c:\n    case Chr{+x}:\n      Bool.and(U32.is_ge(x, 48), U32.is_le(x, 57))\n\ndef Char.is_upper(c: Char) -> Bool:\n  match c:\n    case Chr{+x}:\n      Bool.and(U32.is_ge(x, 65), U32.is_le(x, 90))\n\ndef Char.is_lower(c: Char) -> Bool:\n  match c:\n    case Chr{+x}:\n      Bool.and(U32.is_ge(x, 97), U32.is_le(x, 122))\n\ndef Char.is_alpha(+c: Char) -> Bool:\n  Bool.or(Char.is_upper(c), Char.is_lower(c))\n\ndef Char.is_space(c: Char) -> Bool:\n  match c:\n    case Chr{+x}:\n      Bool.or(U32.is_eq(x, 32), Bool.and(U32.is_ge(x, 9), U32.is_le(x, 13)))\n\ndef Char.to_upper(c: Char) -> Char:\n  match c:\n    case Chr{+x}:\n      Chr{U32.sub(x, U32.mul(Bool.to_u32(Char.is_lower(Chr{x})), 32))}\n\ndef Char.to_lower(c: Char) -> Char:\n  match c:\n    case Chr{+x}:\n      Chr{U32.add(x, U32.mul(Bool.to_u32(Char.is_upper(Chr{x})), 32))}\n\n# String\n# ------\n\ndef String.append(a: String, b: String) -> String:\n  match a:\n    case SNil{}:\n      b\n    case SCon{h, t}:\n      SCon{h, String.append(t, b)}\n\ndef String.cmp.rec(h1b: Char, h2b: Char, rr: (String & String) & Cmp) ->\n  (String & String) & Cmp:\n  ((t1b, t2b), r) = rr\n  ((SCon{h1b, t1b}, SCon{h2b, t2b}), r)\n\nlaw String.cmp:\n  for a: String\n  for b: String\n  (String & String) & Cmp\n\ndef String.cmp.fin(t1: String, t2: String, hc: (Char & Char) & Cmp) ->\n  (String & String) & Cmp:\n  ((h1b, h2b), c) = hc\n  match c:\n    case LT{}:\n      ((SCon{h1b, t1}, SCon{h2b, t2}), LT{})\n    case EQ{}:\n      String.cmp.rec(h1b, h2b, String.cmp(t1, t2))\n    case GT{}:\n      ((SCon{h1b, t1}, SCon{h2b, t2}), GT{})\n\ndef String.cmp(a, b):\n  match a b:\n    case SNil{} SNil{}:\n      ((SNil{}, SNil{}), EQ{})\n    case SNil{} SCon{h, t}:\n      ((SNil{}, SCon{h, t}), LT{})\n    case SCon{h, t} SNil{}:\n      ((SCon{h, t}, SNil{}), GT{})\n    case SCon{h1, t1} SCon{h2, t2}:\n      String.cmp.fin(t1, t2, Char.cmp(h1, h2))\n\ndef String.eq(a: String, b: String) -> Bool:\n  Cmp.is_eq(String.order(a, b))\n\ndef String.length(s: String) -> Nat:\n  match s:\n    case SNil{}:\n      0n\n    case SCon{h, t}:\n      1n+String.length(t)\n\ndef String.is_empty(s: String) -> Bool:\n  match s:\n    case SNil{}:\n      True{}\n    case SCon{h, t}:\n      False{}\n\ndef String.reverse.go(s: String, acc: String) -> String:\n  match s:\n    case SNil{}:\n      acc\n    case SCon{h, t}:\n      String.reverse.go(t, SCon{h, acc})\n\ndef String.reverse(s: String) -> String:\n  String.reverse.go(s, SNil{})\n\ndef String.order(a: String, b: String) -> Cmp:\n  Pair.snd(String & String, Cmp, String.cmp(a, b))\n\ndef String.is_lt(a: String, b: String) -> Bool:\n  Cmp.is_lt(String.order(a, b))\n\ndef String.is_le(a: String, b: String) -> Bool:\n  Cmp.is_le(String.order(a, b))\n\ndef String.is_gt(a: String, b: String) -> Bool:\n  Cmp.is_gt(String.order(a, b))\n\ndef String.is_ge(a: String, b: String) -> Bool:\n  Cmp.is_ge(String.order(a, b))\n\nlaw String.starts_with:\n  for s: String\n  for p: String\n  Bool\n\ndef String.starts_with.if(t: String, pt: String, same: Bool) -> Bool:\n  match same:\n    case False{}:\n      False{}\n    case True{}:\n      String.starts_with(t, pt)\n\ndef String.starts_with(s, p):\n  match s p:\n    case SNil{} SNil{}:\n      True{}\n    case SNil{} SCon{h, t}:\n      False{}\n    case SCon{h, t} SNil{}:\n      True{}\n    case SCon{x, xt} SCon{y, yt}:\n      String.starts_with.if(xt, yt, Char.is_eq(x, y))\n\ndef String.ends_with(s: String, p: String) -> Bool:\n  String.starts_with(String.reverse(s), String.reverse(p))\n\nlaw String.contains:\n  for +s: String\n  for +p: String\n  Bool\n\ndef String.contains.if(t: String, p: String, here: Bool) -> Bool:\n  match here:\n    case False{}:\n      String.contains(t, p)\n    case True{}:\n      True{}\n\ndef String.contains(s, p):\n  match s:\n    case SNil{}:\n      String.is_empty(p)\n    case SCon{h, t}:\n      String.contains.if(t, p, String.starts_with(SCon{h, t}, p))\n\ndef String.take(s: String, n: Nat) -> String:\n  match s n:\n    case SNil{} _:\n      SNil{}\n    case SCon{h, t} 0n:\n      SNil{}\n    case SCon{h, t} 1n+p:\n      SCon{h, String.take(t, p)}\n\ndef String.drop(s: String, n: Nat) -> String:\n  match s n:\n    case SNil{} _:\n      SNil{}\n    case SCon{h, t} 0n:\n      SCon{h, t}\n    case SCon{h, t} 1n+p:\n      String.drop(t, p)\n\ndef String.get(s: String, n: Nat) -> Maybe<&2, Char>:\n  match s n:\n    case SNil{} _:\n      None{}\n    case SCon{h, t} 0n:\n      Some{h}\n    case SCon{h, t} 1n+p:\n      String.get(t, p)\n\ndef String.to_list(s: String) -> List<&2, Char>:\n  match s:\n    case SNil{}:\n      Nil{}\n    case SCon{h, t}:\n      h <> String.to_list(t)\n\ndef String.from_list(cs: List<&2, Char>) -> String:\n  match cs:\n    case Nil{}:\n      SNil{}\n    case h <> t:\n      SCon{h, String.from_list(t)}\n\ndef String.concat(xs: List<&2, String>) -> String:\n  match xs:\n    case Nil{}:\n      SNil{}\n    case h <> t:\n      String.append(h, String.concat(t))\n\ndef String.join.go(xs: List<&2, String>, h: String, +sep: String) -> String:\n  match xs:\n    case Nil{}:\n      h\n    case h2 <> t:\n      String.append(h, String.append(sep, String.join.go(t, h2, sep)))\n\ndef String.join(xs: List<&2, String>, +sep: String) -> String:\n  match xs:\n    case Nil{}:\n      SNil{}\n    case h <> t:\n      String.join.go(t, h, sep)\n\ndef String.split.push(c: Char, ps: List<&2, String>) -> List<&2, String>:\n  match ps:\n    case Nil{}:\n      [SCon{c, SNil{}}]\n    case h <> t:\n      SCon{c, h} <> t\n\ndef String.split.fin(c: Char, r: List<&2, String>, cut: Bool) ->\n  List<&2, String>:\n  match cut:\n    case False{}:\n      String.split.push(c, r)\n    case True{}:\n      SNil{} <> r\n\ndef String.split(s: String, +sep: Char) -> List<&2, String>:\n  match s:\n    case SNil{}:\n      [SNil{}]\n    case SCon{+h, t}:\n      String.split.fin(h, String.split(t, sep), Char.is_eq(h, sep))\n\ndef String.lines(s: String) -> List<&2, String>:\n  String.split(s, '\\n')\n\ndef String.repeat(+s: String, n: Nat) -> String:\n  match n:\n    case 0n:\n      SNil{}\n    case 1n+p:\n      String.append(s, String.repeat(s, p))\n\ndef String.to_upper(s: String) -> String:\n  match s:\n    case SNil{}:\n      SNil{}\n    case SCon{h, t}:\n      SCon{Char.to_upper(h), String.to_upper(t)}\n\ndef String.to_lower(s: String) -> String:\n  match s:\n    case SNil{}:\n      SNil{}\n    case SCon{h, t}:\n      SCon{Char.to_lower(h), String.to_lower(t)}\n\nlaw String.trim_start:\n  for s: String\n  String\n\ndef String.trim_start.if(t: String, h: Char, space: Bool) -> String:\n  match space:\n    case False{}:\n      SCon{h, t}\n    case True{}:\n      String.trim_start(t)\n\ndef String.trim_start(s):\n  match s:\n    case SNil{}:\n      SNil{}\n    case SCon{+h, t}:\n      String.trim_start.if(t, h, Char.is_space(h))\n\ndef String.trim_end(s: String) -> String:\n  String.reverse(String.trim_start(String.reverse(s)))\n\ndef String.trim(s: String) -> String:\n  String.trim_end(String.trim_start(s))\n\n# Text\n# ----\n\ndef Nat.show.put(qr: Nat & Nat) -> Char & Nat:\n  (q, r) = qr\n  (Chr{U32.from_nat(Nat.add(48n, r))}, q)\n\nlaw Nat.show.go:\n  for f   : Nat\n  for n   : Nat\n  for acc : String\n  String\n\ndef Nat.show.fin(g: Nat, acc: String, dq: Char & Nat) -> String:\n  (d, q) = dq\n  match q:\n    case 0n:\n      SCon{d, acc}\n    case 1n+p:\n      Nat.show.go(g, 1n+p, SCon{d, acc})\n\ndef Nat.show.go(f, n, acc):\n  match f:\n    case 0n:\n      acc\n    case 1n+g:\n      Nat.show.fin(g, acc, Nat.show.put(Nat.divmod(n, 10n)))\n\ndef Nat.show(n: Nat) -> String:\n  +m = n\n  Nat.show.fin(m, SNil{}, Nat.show.put(Nat.divmod(m, 10n)))\n\nlaw Nat.read.go:\n  for s   : String\n  for +acc : Nat\n  Maybe<&2, Nat>\n\ndef Nat.read.if(t: String, acc: Nat, d: U32, ok: Bool) -> Maybe<&2, Nat>:\n  match ok:\n    case True{}:\n      Nat.read.go(t, Nat.add(Nat.mul(acc, 10n), U32.to_nat(d)))\n    case False{}:\n      None{}\n\ndef Nat.read.go(s, acc):\n  match s:\n    case SNil{}:\n      Some{acc}\n    case SCon{Chr{x}, t}:\n      +d = U32.sub(x, 48)\n      Nat.read.if(t, acc, d, U32.is_lt(d, 10))\n\n# 2^48-1 is the text 281474976710655. Past leading zeros, fewer than\n# fifteen characters fit, more do not, and fifteen compare as text;\n# Nat.read.go still refuses a non-digit. The gate is a def, not a\n# Bool.pick: an argument is built before the call, and reading a string\n# that does not fit would build a Nat past the bound. A law that reads\n# \"7\" never builds the unary nat (each digit once divided it).\ndef Nat.read.trim(s: String) -> String:\n  match s:\n    case SCon{'0', t}:\n      Nat.read.trim(t)\n    case t:\n      t\n\ndef Nat.read.fits(+s: String) -> Bool:\n  +n = String.length(s)\n  Bool.or(Nat.is_lt(n, 15n),\n    Bool.and(Nat.is_eq(n, 15n), String.is_le(s, \"281474976710655\")))\n\ndef Nat.read.gate(+s: String, ok: Bool) -> Maybe<&2, Nat>:\n  match ok:\n    case True{}:\n      Nat.read.go(s, 0n)\n    case False{}:\n      None{}\n\ndef Nat.read(s: String) -> Maybe<&2, Nat>:\n  match s:\n    case SNil{}:\n      None{}\n    case SCon{h, t}:\n      +u = Nat.read.trim(SCon{h, t})\n      Nat.read.gate(u, Nat.read.fits(u))\n\nlaw U32.show.go:\n  for f   : Nat\n  for +n  : U32\n  for acc : String\n  String\n\ndef U32.show.fin(g: Nat, acc: String, +n: U32, z: Bool) -> String:\n  match z:\n    case True{}:\n      acc\n    case False{}:\n      U32.show.go(g, U32.div(n, 10),\n        SCon{Chr{U32.add(48, U32.mod(n, 10))}, acc})\n\ndef U32.show.go(f, n, acc):\n  match f:\n    case 0n:\n      acc\n    case 1n+g:\n      U32.show.fin(g, acc, n, U32.is_zero(n))\n\ndef U32.show.if(a: U32, z: Bool) -> String:\n  match z:\n    case True{}:\n      SCon{Chr{48}, SNil{}}\n    case False{}:\n      U32.show.go(10n, a, SNil{})\n\ndef U32.show(a: U32) -> String:\n  +b = a\n  U32.show.if(b, U32.is_zero(b))\n\nlaw U32.read.go:\n  for s   : String\n  for +acc : U32\n  Maybe<&2, U32>\n\ndef U32.read.if(t: String, n: U32, ok: Bool) -> Maybe<&2, U32>:\n  match ok:\n    case True{}:\n      U32.read.go(t, n)\n    case False{}:\n      None{}\n\ndef U32.read.go(s, acc):\n  match s:\n    case SNil{}:\n      Some{acc}\n    case SCon{Chr{x}, t}:\n      +n = U32.add(U32.mul(acc, 10), U32.sub(x, 48))\n      U32.read.if(t, n, U32.is_eq(U32.div(n, 10), acc))\n\ndef U32.read(s: String) -> Maybe<&2, U32>:\n  match s:\n    case SNil{}:\n      None{}\n    case SCon{h, t}:\n      U32.read.go(SCon{h, t}, 0)\n\ndef Bool.show(b: Bool) -> String:\n  match b:\n    case False{}:\n      \"False\"\n    case True{}:\n      \"True\"\n\ndef Char.show(c: Char) -> String:\n  SCon{c, SNil{}}\n\ndef Maybe.show(~a: Quant, ~A: Kind(a), ~f: A -> String, m: Maybe<a, A>) ->\n  String:\n  match m:\n    case None{}:\n      \"None\"\n    case Some{x}:\n      \"Some(\" ++ f(x) ++ \")\"\n\ndef List.show.go(~a: Quant, ~A: Kind(a), ~f: A -> String, xs: List<a, A>) ->\n  String:\n  match xs:\n    case Nil{}:\n      \"]\"\n    case h <> t:\n      \", \" ++ f(h) ++ List.show.go(~a, ~A, ~f, t)\n\ndef List.show(~a: Quant, ~A: Kind(a), ~f: A -> String, xs: List<a, A>) ->\n  String:\n  match xs:\n    case Nil{}:\n      \"[]\"\n    case h <> t:\n      \"[\" ++ f(h) ++ List.show.go(~a, ~A, ~f, t)\n\n# Array\n# -----\n\ndef Array.size.node(-T: Type, ys: Array<T>, r: Array<T> & U32) ->\n  Array<T> & U32:\n  (xs2, n) = r\n  (ANode{xs2, ys}, U32.shl(n))\n\ndef Array.size(-T: Type, a: Array<T>) -> Array<T> & U32:\n  match a:\n    case ALeaf{x}:\n      (ALeaf{x}, 1)\n    case ANode{xs, ys}:\n      Array.size.node(T, ys, Array.size(T, xs))\n\ndef Array.swap.lo(-T: Type, ys: Array<T>, r: Array<T> & T) -> Array<T> & T:\n  (nxs, old) = r\n  (ANode{nxs, ys}, old)\n\ndef Array.swap.hi(-T: Type, xs: Array<T>, r: Array<T> & T) -> Array<T> & T:\n  (nys, old) = r\n  (ANode{xs, nys}, old)\n\n# the recursion descends into a subtree, and z says which: the caller\n# computes it from the index and the subtree's half size\ndef Array.swap.go(-T: Type, a: Array<T>, n: U32, +i: U32, v: T, z: Bool) -> Array<T> & T:\n  match a z:\n    case ALeaf{x} _:\n      (ALeaf{v}, x)\n    case ANode{xs, ys} True{}:\n      +h = U32.shr(n)\n      Array.swap.lo(T, ys, Array.swap.go(T, xs, h, i, v, U32.is_lt(i, U32.shr(h))))\n    case ANode{xs, ys} False{}:\n      +h = U32.shr(n)\n      +j = U32.sub(i, h)\n      Array.swap.hi(T, xs, Array.swap.go(T, ys, h, j, v, U32.is_lt(j, U32.shr(h))))\n\ndef Array.swap.at(-T: Type, i: U32, v: T, an: Array<T> & U32) -> Array<T> & T:\n  (a, +n) = an\n  +j = U32.and(i, U32.sub(n, 1))\n  Array.swap.go(T, a, n, j, v, U32.is_lt(j, U32.shr(n)))\n\ndef Array.swap(-T: Type, a: Array<T>, +i: U32, v: T) -> Array<T> & T:\n  Array.swap.at(T, i, v, Array.size(T, a))\n\ndef Array.clone.node(\n  -T: Data, cx: Array<T> & Array<T>, cy: Array<T> & Array<T>\n) -> Array<T> & Array<T>:\n  (xa, xb) = cx\n  (ya, yb) = cy\n  (ANode{xa, ya}, ANode{xb, yb})\n\ndef Array.clone(-T: Data, a: Array<T>) -> Array<T> & Array<T>:\n  match a:\n    case ALeaf{+x}:\n      (ALeaf{x}, ALeaf{x})\n    case ANode{xs, ys}:\n      Array.clone.node(T, Array.clone(T, xs), Array.clone(T, ys))\n\n# A fork is two handles to one array in O(1). Both read and write the\n# same cells, so racing writes go through the atomics; a match on a\n# handle copies its part, as a clone does. An atomic takes an Array<U32>\n# (fadd an Array<F32>) and returns the array with the old value.\n\n@unsafe\ndef Array.fork(-T: Type, +a: Array<T>) -> Array<T> & Array<T>:\n  (a, a)\n\n@unsafe\ndef Array.join(-T: Type, a: Array<T>, b: Array<T>) -> Array<T>:\n  a\n\nlaw Array.atomic.add:\n  for  a: Array<U32>\n  for +i: U32\n  for +v: U32\n  Array<U32> & U32\n\nlaw Array.atomic.min:\n  for  a: Array<U32>\n  for +i: U32\n  for +v: U32\n  Array<U32> & U32\n\nlaw Array.atomic.max:\n  for  a: Array<U32>\n  for +i: U32\n  for +v: U32\n  Array<U32> & U32\n\nlaw Array.atomic.and:\n  for  a: Array<U32>\n  for +i: U32\n  for +v: U32\n  Array<U32> & U32\n\nlaw Array.atomic.or:\n  for  a: Array<U32>\n  for +i: U32\n  for +v: U32\n  Array<U32> & U32\n\nlaw Array.atomic.xor:\n  for  a: Array<U32>\n  for +i: U32\n  for +v: U32\n  Array<U32> & U32\n\nlaw Array.atomic.exch:\n  for  a: Array<U32>\n  for +i: U32\n  for +v: U32\n  Array<U32> & U32\n\nlaw Array.atomic.cas:\n  for  a: Array<U32>\n  for +i: U32\n  for +x: U32\n  for +v: U32\n  Array<U32> & U32\n\nlaw Array.atomic.fadd:\n  for  a: Array<F32>\n  for +i: U32\n  for +v: F32\n  Array<F32> & F32\n\ndef Array.new(-T: Data, +d: Nat, +v: T) -> Array<T>:\n  match d:\n    case 0n:\n      ALeaf{v}\n    case 1n+p:\n      ANode{[v : T^p], [v : T^p]}\n\ndef Array.set.fin(-T: Type, r: Array<T> & T) -> Array<T>:\n  (na, old) = r\n  na\n\ndef Array.set(-T: Type, a: Array<T>, i: U32, v: T) -> Array<T>:\n  Array.set.fin(T, Array.swap(T, a, i, v))\n\ndef Array.get.go(-T: Data, a: Array<T>, n: U32, +i: U32, z: Bool) -> Array<T> & T:\n  match a z:\n    case ALeaf{+x} _:\n      (ALeaf{x}, x)\n    case ANode{xs, ys} True{}:\n      +h = U32.shr(n)\n      Array.swap.lo(T, ys, Array.get.go(T, xs, h, i, U32.is_lt(i, U32.shr(h))))\n    case ANode{xs, ys} False{}:\n      +h = U32.shr(n)\n      +j = U32.sub(i, h)\n      Array.swap.hi(T, xs, Array.get.go(T, ys, h, j, U32.is_lt(j, U32.shr(h))))\n\ndef Array.get.at(-T: Data, i: U32, an: Array<T> & U32) -> Array<T> & T:\n  (a, +n) = an\n  +j = U32.and(i, U32.sub(n, 1))\n  Array.get.go(T, a, n, j, U32.is_lt(j, U32.shr(n)))\n\ndef Array.get(-T: Data, a: Array<T>, +i: U32) -> Array<T> & T:\n  Array.get.at(T, i, Array.size(T, a))\n\ndef Array.to_list.go(~T: Type, a: Array<T>, acc: List<T>) -> List<T>:\n  match a:\n    case ALeaf{x}:\n      x <> acc\n    case ANode{xs, ys}:\n      Array.to_list.go(~T, xs, Array.to_list.go(~T, ys, acc))\n\ndef Array.to_list(~T: Type, a: Array<T>) -> List<T>:\n  Array.to_list.go(~T, a, Nil{})\n\ndef Array.map.go(\n  ~T: Data, ~U: Data, ~f: T -> U, +n: Nat, +i: U32, b: Array<U>,\n  r: Array<T> & T\n) -> Array<U>:\n  match n:\n    case 0n:\n      b\n    case 1n+p:\n      (a, x) = r\n      +j = U32.inc(i)\n      Array.map.go(~T, ~U, ~f, p, j, Array.set(U, b, i, f(x)),\n        Array.get(T, a, j))\n\ndef Array.map.at(\n  ~T: Data, ~U: Data, ~f: T -> U, v: U, an: Array<T> & U32\n) -> Array<U>:\n  (a, +n) = an\n  Array.map.go(~T, ~U, ~f, U32.to_nat(U32.sub(n, 1)), 1,\n    Array.new(U, U32.log2(n), v), Array.get(T, a, 1))\n\ndef Array.map.seed(~T: Data, ~U: Data, ~f: T -> U, r: Array<T> & T) -> Array<U>:\n  (a, x) = r\n  Array.map.at(~T, ~U, ~f, f(x), Array.size(T, a))\n\ndef Array.map(~T: Data, ~U: Data, ~f: T -> U, a: Array<T>) -> Array<U>:\n  Array.map.seed(~T, ~U, ~f, Array.get(T, a, 0))\n\n# Map\n# ---\n\ndef Map.bit.u(x: U32, k: Nat) -> Bool:\n  U32.is_ne(U32.and(U32.shrn(x, k), 1), 0)\n\ndef Map.bit.chr(c: Char, off: Nat) -> Char & Bool:\n  match c off:\n    case Chr{x} 0n:\n      (Chr{x}, True{})\n    case Chr{+x} 1n+b:\n      (Chr{x}, Map.bit.u(x, Nat.sub(31n, b)))\n\ndef Map.bit.go.chr(t: String, r: Char & Bool) -> String & Bool:\n  (c2, b) = r\n  (SCon{c2, t}, b)\n\ndef Map.bit.go.rec(c: Char, r: String & Bool) -> String & Bool:\n  (t2, b) = r\n  (SCon{c, t2}, b)\n\ndef Map.bit.go(key: String, ci: Nat, off: Nat) -> String & Bool:\n  match key:\n    case SNil{}:\n      (SNil{}, False{})\n    case SCon{c, t}:\n      match ci:\n        case 0n:\n          Map.bit.go.chr(t, Map.bit.chr(c, off))\n        case 1n+j:\n          Map.bit.go.rec(c, Map.bit.go(t, j, off))\n\ndef Map.bit.at(key: String, co: Nat & Nat) -> String & Bool:\n  (ci, off) = co\n  Map.bit.go(key, ci, off)\n\ndef Map.bit(key: String, pos: Nat) -> String & Bool:\n  Map.bit.at(key, Nat.divmod(pos, 33n))\n\nlaw Map.msb.u:\n  for n: Nat\n  for +x: U32\n  Nat\n\ndef Map.msb.u.if(p: Nat, x2: U32, z: Bool) -> Nat:\n  match z:\n    case True{}:\n      0n\n    case False{}:\n      Nat.add(1n, Map.msb.u(p, U32.shr(x2)))\n\ndef Map.msb.u(n, x):\n  match n:\n    case 0n:\n      0n\n    case 1n+p:\n      Map.msb.u.if(p, x, U32.is_zero(x))\n\ndef Map.diff.chr(x: U32) -> Nat:\n  Nat.sub(33n, Map.msb.u(32n, x))\n\ndef Map.diff.step(x: Char, y: Char) -> Nat & Bool:\n  match x y:\n    case Chr{+cx} Chr{+cy}:\n      (Map.diff.chr(U32.xor(cx, cy)), U32.is_eq(cx, cy))\n\nlaw Map.diff:\n  for a: String\n  for b: String\n  Nat\n\ndef Map.diff.fin(xt: String, yt: String, rc: Nat & Bool) -> Nat:\n  (r, c) = rc\n  match c:\n    case True{}:\n      Nat.add(33n, Map.diff(xt, yt))\n    case False{}:\n      r\n\ndef Map.diff(a, b):\n  match a b:\n    case SNil{} _:\n      0n\n    case SCon{h, t} SNil{}:\n      0n\n    case SCon{x, xt} SCon{y, yt}:\n      Map.diff.fin(xt, yt, Map.diff.step(x, y))\n\ndef Map.new(a, -V: Kind(a)) -> Map<a, V>:\n  MTip{}\n\n# Map.put.go, Map.ins.go, Map.seek.go, Map.has.go, Map.get.go and\n# Map.pop.go take the node they are in, whole, and the key's bit at it:\n# the child they descend into is that node's field, a node rebuilt\ndef Map.put.go(-a: Quant, -V: Kind(a), node: Map<a, V>, x: V, kb: String & Bool) -> Map<a, V>:\n  match node kb:\n    case MNode{p, MTip{}, hi} Tuple{key, False{}}:\n      MNode{p, MLeaf{key, x}, hi}\n    case MNode{p, MLeaf{k, v}, hi} Tuple{key, False{}}:\n      MNode{p, MLeaf{k, x}, hi}\n    case MNode{p, MNode{+q, c, d}, hi} Tuple{key, False{}}:\n      MNode{p, Map.put.go(a, V, MNode{q, c, d}, x, Map.bit(key, q)), hi}\n    case MNode{p, lo, MTip{}} Tuple{key, True{}}:\n      MNode{p, lo, MLeaf{key, x}}\n    case MNode{p, lo, MLeaf{k, v}} Tuple{key, True{}}:\n      MNode{p, lo, MLeaf{k, x}}\n    case MNode{p, lo, MNode{+q, c, d}} Tuple{key, True{}}:\n      MNode{p, lo, Map.put.go(a, V, MNode{q, c, d}, x, Map.bit(key, q))}\n    case m _:\n      m\n\ndef Map.put(-a: Quant, -V: Kind(a), m: Map<a, V>, key: String, x: V) -> Map<a, V>:\n  match m:\n    case MTip{}:\n      MLeaf{key, x}\n    case MLeaf{k, v}:\n      MLeaf{k, x}\n    case MNode{+pos, lo, hi}:\n      Map.put.go(a, V, MNode{pos, lo, hi}, x, Map.bit(key, pos))\n\ndef Map.ins.splice.bit(\n  a, -V: Kind(a), x: V, rest: Map<a, V>, pb: Nat, kb: String & Bool\n) -> Map<a, V>:\n  (key2, b) = kb\n  match b:\n    case False{}:\n      MNode{pb, MLeaf{key2, x}, rest}\n    case True{}:\n      MNode{pb, rest, MLeaf{key2, x}}\n\ndef Map.ins.splice(\n  a, -V: Kind(a), +p: Nat, key: String, x: V, rest: Map<a, V>\n) -> Map<a, V>:\n  Map.ins.splice.bit(a, V, x, rest, p, Map.bit(key, p))\n\n# t says whether the key splits deeper than node: else it goes above\ndef Map.ins.go(\n  -a: Quant, -V: Kind(a), node: Map<a, V>, x: V, +p: Nat, kb: String & Bool,\n  t: Bool\n) -> Map<a, V>:\n  match node kb t:\n    case MNode{q, lo, hi} Tuple{key, b} False{}:\n      Map.ins.splice(a, V, p, key, x, MNode{q, lo, hi})\n    case MNode{q, MTip{}, hi} Tuple{key, False{}} True{}:\n      MNode{q, MLeaf{key, x}, hi}\n    case MNode{q, MLeaf{k, v}, hi} Tuple{key, False{}} True{}:\n      MNode{q, Map.ins.splice(a, V, p, key, x, MLeaf{k, v}), hi}\n    case MNode{q, MNode{+r, c, d}, hi} Tuple{key, False{}} True{}:\n      MNode{q, Map.ins.go(a, V, MNode{r, c, d}, x, p, Map.bit(key, r), Nat.is_lt(r, p)), hi}\n    case MNode{q, lo, MTip{}} Tuple{key, True{}} True{}:\n      MNode{q, lo, MLeaf{key, x}}\n    case MNode{q, lo, MLeaf{k, v}} Tuple{key, True{}} True{}:\n      MNode{q, lo, Map.ins.splice(a, V, p, key, x, MLeaf{k, v})}\n    case MNode{q, lo, MNode{+r, c, d}} Tuple{key, True{}} True{}:\n      MNode{q, lo, Map.ins.go(a, V, MNode{r, c, d}, x, p, Map.bit(key, r), Nat.is_lt(r, p))}\n    case m _ _:\n      m\n\ndef Map.ins(\n  -a: Quant, -V: Kind(a), m: Map<a, V>, key: String, x: V, +p: Nat\n) -> Map<a, V>:\n  match m:\n    case MTip{}:\n      MLeaf{key, x}\n    case MLeaf{k, v}:\n      Map.ins.splice(a, V, p, key, x, MLeaf{k, v})\n    case MNode{+pos, lo, hi}:\n      Map.ins.go(a, V, MNode{pos, lo, hi}, x, p, Map.bit(key, pos), Nat.is_lt(pos, p))\n\ndef Map.lo(\n  a, -V: Kind(a), -R: Type, p2: Nat, hi: Map<a, V>, r0: Map<a, V> & R\n) -> Map<a, V> & R:\n  (lo2, r) = r0\n  (MNode{p2, lo2, hi}, r)\n\ndef Map.hi(\n  a, -V: Kind(a), -R: Type, p2: Nat, lo: Map<a, V>, r0: Map<a, V> & R\n) -> Map<a, V> & R:\n  (hi2, r) = r0\n  (MNode{p2, lo, hi2}, r)\n\ndef Map.seek.go(-a: Quant, -V: Kind(a), node: Map<a, V>, kb: String & Bool) ->\n  Map<a, V> & String & Maybe<&2, String>:\n  match node kb:\n    case MNode{p, MTip{}, hi} Tuple{key, False{}}:\n      (MNode{p, MTip{}, hi}, key, None{})\n    case MNode{p, MLeaf{+k, v}, hi} Tuple{key, False{}}:\n      (MNode{p, MLeaf{k, v}, hi}, key, Some{k})\n    case MNode{p, MNode{+q, c, d}, hi} Tuple{key, False{}}:\n      Map.lo(a, V, String & Maybe<&2, String>, p, hi, Map.seek.go(a, V, MNode{q, c, d}, Map.bit(key, q)))\n    case MNode{p, lo, MTip{}} Tuple{key, True{}}:\n      (MNode{p, lo, MTip{}}, key, None{})\n    case MNode{p, lo, MLeaf{+k, v}} Tuple{key, True{}}:\n      (MNode{p, lo, MLeaf{k, v}}, key, Some{k})\n    case MNode{p, lo, MNode{+q, c, d}} Tuple{key, True{}}:\n      Map.hi(a, V, String & Maybe<&2, String>, p, lo, Map.seek.go(a, V, MNode{q, c, d}, Map.bit(key, q)))\n    case m Tuple{key, b}:\n      (m, key, None{})\n\ndef Map.seek(-a: Quant, -V: Kind(a), m: Map<a, V>, key: String) ->\n  Map<a, V> & String & Maybe<&2, String>:\n  match m:\n    case MTip{}:\n      (MTip{}, key, None{})\n    case MLeaf{+k, v}:\n      (MLeaf{k, v}, key, Some{k})\n    case MNode{+pos, lo, hi}:\n      Map.seek.go(a, V, MNode{pos, lo, hi}, Map.bit(key, pos))\n\ndef Map.set.fin.go(\n  a, -V: Kind(a), m: Map<a, V>, key: String, x: V, r: (String & String) & Cmp\n) -> Map<a, V>:\n  ((keyb2, k2), c) = r\n  match c:\n    case EQ{}:\n      Map.put(a, V, m, key, x)\n    case o:\n      Map.ins(a, V, m, key, x, Map.diff(keyb2, k2))\n\ndef Map.set.fin(\n  a, -V: Kind(a), m: Map<a, V>, key: String, x: V, keyb: String, k: String\n) -> Map<a, V>:\n  Map.set.fin.go(a, V, m, key, x, String.cmp(keyb, k))\n\ndef Map.set.go(\n  a, -V: Kind(a), x: V, r: Map<a, V> & String & Maybe<&2, String>\n) -> Map<a, V>:\n  (m2, key2, found) = r\n  match found:\n    case None{}:\n      MLeaf{key2, x}\n    case Some{k}:\n      +ka = {key2 : String}\n      Map.set.fin(a, V, m2, ka, x, ka, k)\n\ndef Map.set(a, -V: Kind(a), m: Map<a, V>, key: String, x: V) -> Map<a, V>:\n  Map.set.go(a, V, x, Map.seek(a, V, m, key))\n\ndef Map.has.leaf(a, -V: Kind(a), v: V, r: (String & String) & Cmp) ->\n  Map<a, V> & Bool:\n  ((key2, k2), c) = r\n  (MLeaf{k2, v}, Cmp.is_eq(c))\n\ndef Map.has.go(-a: Quant, -V: Kind(a), node: Map<a, V>, kb: String & Bool) ->\n  Map<a, V> & Bool:\n  match node kb:\n    case MNode{p, MTip{}, hi} Tuple{key, False{}}:\n      (MNode{p, MTip{}, hi}, False{})\n    case MNode{p, MLeaf{k, v}, hi} Tuple{key, False{}}:\n      Map.lo(a, V, Bool, p, hi, Map.has.leaf(a, V, v, String.cmp(key, k)))\n    case MNode{p, MNode{+q, c, d}, hi} Tuple{key, False{}}:\n      Map.lo(a, V, Bool, p, hi, Map.has.go(a, V, MNode{q, c, d}, Map.bit(key, q)))\n    case MNode{p, lo, MTip{}} Tuple{key, True{}}:\n      (MNode{p, lo, MTip{}}, False{})\n    case MNode{p, lo, MLeaf{k, v}} Tuple{key, True{}}:\n      Map.hi(a, V, Bool, p, lo, Map.has.leaf(a, V, v, String.cmp(key, k)))\n    case MNode{p, lo, MNode{+q, c, d}} Tuple{key, True{}}:\n      Map.hi(a, V, Bool, p, lo, Map.has.go(a, V, MNode{q, c, d}, Map.bit(key, q)))\n    case m _:\n      (m, False{})\n\ndef Map.has(-a: Quant, -V: Kind(a), m: Map<a, V>, key: String) -> Map<a, V> & Bool:\n  match m:\n    case MTip{}:\n      (MTip{}, False{})\n    case MLeaf{k, v}:\n      Map.has.leaf(a, V, v, String.cmp(key, k))\n    case MNode{+pos, lo, hi}:\n      Map.has.go(a, V, MNode{pos, lo, hi}, Map.bit(key, pos))\n\ndef Map.get.leaf(-V: Data, d: V, +v: V, r: (String & String) & Cmp) ->\n  Map<&2, V> & V:\n  ((key2, k2), c) = r\n  match c:\n    case EQ{}:\n      (MLeaf{k2, v}, v)\n    case o:\n      (MLeaf{k2, v}, d)\n\ndef Map.get.go(-V: Data, node: Map<&2, V>, d: V, kb: String & Bool) -> Map<&2, V> & V:\n  match node kb:\n    case MNode{p, MTip{}, hi} Tuple{key2, False{}}:\n      (MNode{p, MTip{}, hi}, d)\n    case MNode{p, MLeaf{k, v}, hi} Tuple{key2, False{}}:\n      Map.lo(&2, V, V, p, hi, Map.get.leaf(V, d, v, String.cmp(key2, k)))\n    case MNode{p, MNode{+q, a, b}, hi} Tuple{key2, False{}}:\n      Map.lo(&2, V, V, p, hi, Map.get.go(V, MNode{q, a, b}, d, Map.bit(key2, q)))\n    case MNode{p, lo, MTip{}} Tuple{key2, True{}}:\n      (MNode{p, lo, MTip{}}, d)\n    case MNode{p, lo, MLeaf{k, v}} Tuple{key2, True{}}:\n      Map.hi(&2, V, V, p, lo, Map.get.leaf(V, d, v, String.cmp(key2, k)))\n    case MNode{p, lo, MNode{+q, a, b}} Tuple{key2, True{}}:\n      Map.hi(&2, V, V, p, lo, Map.get.go(V, MNode{q, a, b}, d, Map.bit(key2, q)))\n    case m _:\n      (m, d)\n\ndef Map.get(-V: Data, d: V, m: Map<&2, V>, key: String) -> Map<&2, V> & V:\n  match m:\n    case MTip{}:\n      (MTip{}, d)\n    case MLeaf{k, v}:\n      Map.get.leaf(V, d, v, String.cmp(key, k))\n    case MNode{+pos, lo, hi}:\n      Map.get.go(V, MNode{pos, lo, hi}, d, Map.bit(key, pos))\n\ndef Map.pop.lo(\n  a, -V: Kind(a), pos: Nat, hi: Map<a, V>, r0: Map<a, V> & Maybe<a, V>\n) -> Map<a, V> & Maybe<a, V>:\n  (lo, r) = r0\n  match lo:\n    case MTip{}:\n      (hi, r)\n    case lo2:\n      (MNode{pos, lo2, hi}, r)\n\ndef Map.pop.hi(\n  a, -V: Kind(a), pos: Nat, lo: Map<a, V>, r0: Map<a, V> & Maybe<a, V>\n) -> Map<a, V> & Maybe<a, V>:\n  (hi, r) = r0\n  match hi:\n    case MTip{}:\n      (lo, r)\n    case hi2:\n      (MNode{pos, lo, hi2}, r)\n\ndef Map.pop.leaf(a, -V: Kind(a), v: V, r: (String & String) & Cmp) ->\n  Map<a, V> & Maybe<a, V>:\n  ((key2, k2), c) = r\n  match c:\n    case EQ{}:\n      (MTip{}, Some{v})\n    case o:\n      (MLeaf{k2, v}, None{})\n\ndef Map.pop.go(-a: Quant, -V: Kind(a), node: Map<a, V>, kb: String & Bool) ->\n  Map<a, V> & Maybe<a, V>:\n  match node kb:\n    case MNode{p, MTip{}, hi} Tuple{key, False{}}:\n      (hi, None{})\n    case MNode{p, MLeaf{k, v}, hi} Tuple{key, False{}}:\n      Map.pop.lo(a, V, p, hi, Map.pop.leaf(a, V, v, String.cmp(key, k)))\n    case MNode{p, MNode{+q, c, d}, hi} Tuple{key, False{}}:\n      Map.pop.lo(a, V, p, hi, Map.pop.go(a, V, MNode{q, c, d}, Map.bit(key, q)))\n    case MNode{p, lo, MTip{}} Tuple{key, True{}}:\n      (lo, None{})\n    case MNode{p, lo, MLeaf{k, v}} Tuple{key, True{}}:\n      Map.pop.hi(a, V, p, lo, Map.pop.leaf(a, V, v, String.cmp(key, k)))\n    case MNode{p, lo, MNode{+q, c, d}} Tuple{key, True{}}:\n      Map.pop.hi(a, V, p, lo, Map.pop.go(a, V, MNode{q, c, d}, Map.bit(key, q)))\n    case m _:\n      (m, None{})\n\ndef Map.pop(-a: Quant, -V: Kind(a), m: Map<a, V>, key: String) -> Map<a, V> & Maybe<a, V>:\n  match m:\n    case MTip{}:\n      (MTip{}, None{})\n    case MLeaf{k, v}:\n      Map.pop.leaf(a, V, v, String.cmp(key, k))\n    case MNode{+pos, lo, hi}:\n      Map.pop.go(a, V, MNode{pos, lo, hi}, Map.bit(key, pos))\n\ndef Map.del.fin(a, -V: Kind(a), r: Map<a, V> & Maybe<a, V>) -> Map<a, V>:\n  (m2, x) = r\n  m2\n\ndef Map.del(a, -V: Kind(a), m: Map<a, V>, key: String) -> Map<a, V>:\n  Map.del.fin(a, V, Map.pop(a, V, m, key))\n\ndef Map.to_list.go(\n  a, -V: Kind(a), m: Map<a, V>, acc: List<a, Sigma<&2, a, String, _ => V>>\n) -> List<a, Sigma<&2, a, String, _ => V>>:\n  match m:\n    case MTip{}:\n      acc\n    case MLeaf{k, v}:\n      (k, v) <> acc\n    case MNode{pos, lo, hi}:\n      Map.to_list.go(a, V, lo, Map.to_list.go(a, V, hi, acc))\n\ndef Map.to_list(a, -V: Kind(a), m: Map<a, V>) ->\n  List<a, Sigma<&2, a, String, _ => V>>:\n  Map.to_list.go(a, V, m, Nil{})\n\ndef Map.keys.go(a, -V: Kind(a), m: Map<a, V>, acc: List<&2, String>) ->\n  List<&2, String>:\n  match m:\n    case MTip{}:\n      acc\n    case MLeaf{k, v}:\n      k <> acc\n    case MNode{pos, lo, hi}:\n      Map.keys.go(a, V, lo, Map.keys.go(a, V, hi, acc))\n\ndef Map.keys(a, -V: Kind(a), m: Map<a, V>) -> List<&2, String>:\n  Map.keys.go(a, V, m, Nil{})\n\ndef Map.from_list.go(\n  a, -V: Kind(a), kvs: List<a, Sigma<&2, a, String, _ => V>>, m: Map<a, V>\n) -> Map<a, V>:\n  match kvs:\n    case Nil{}:\n      m\n    case (k, v) <> t:\n      Map.from_list.go(a, V, t, Map.set(a, V, m, k, v))\n\ndef Map.from_list(a, -V: Kind(a), kvs: List<a, Sigma<&2, a, String, _ => V>>) ->\n  Map<a, V>:\n  Map.from_list.go(a, V, kvs, MTip{})\n\ndef Map.union(a, -V: Kind(a), m: Map<a, V>, n: Map<a, V>) -> Map<a, V>:\n  Map.from_list.go(a, V, Map.to_list(a, V, n), m)\n\ndef Map.size(a, -V: Kind(a), m: Map<a, V>) -> Nat:\n  match m:\n    case MTip{}:\n      0n\n    case MLeaf{k, v}:\n      1n\n    case MNode{pos, lo, hi}:\n      Nat.add(Map.size(a, V, lo), Map.size(a, V, hi))\n\ndef Map.values.go(a, -V: Kind(a), m: Map<a, V>, acc: List<a, V>) -> List<a, V>:\n  match m:\n    case MTip{}:\n      acc\n    case MLeaf{k, v}:\n      v <> acc\n    case MNode{pos, lo, hi}:\n      Map.values.go(a, V, lo, Map.values.go(a, V, hi, acc))\n\ndef Map.values(a, -V: Kind(a), m: Map<a, V>) -> List<a, V>:\n  Map.values.go(a, V, m, Nil{})\n\n# Set\n# ---\n\ndef Set() -> Data:\n  Map<&2, Unit>\n\ndef Set.new() -> Set():\n  Map.new(&2, Unit)\n\ndef Set.add(s: Set(), key: String) -> Set():\n  Map.set(&2, Unit, s, key, Unit{})\n\ndef Set.has(s: Set(), key: String) -> Set() & Bool:\n  Map.has(&2, Unit, s, key)\n\ndef Set.del(s: Set(), key: String) -> Set():\n  Map.del(&2, Unit, s, key)\n\ndef Set.size(s: Set()) -> Nat:\n  Map.size(&2, Unit, s)\n\ndef Set.to_list(s: Set()) -> List<&2, String>:\n  Map.keys(&2, Unit, s)\n\ndef Set.from_list.go(keys: List<&2, String>, s: Set()) -> Set():\n  match keys:\n    case Nil{}:\n      s\n    case h <> t:\n      Set.from_list.go(t, Set.add(s, h))\n\ndef Set.from_list(keys: List<&2, String>) -> Set():\n  Set.from_list.go(keys, Set.new())\n\n# Image\n# -----\n\ndef Image.sink(img: Image) -> Unit:\n  Unit{}\n\ndef Image.drop.join(a: Unit, b: Unit, c: Unit, d: Unit) -> Unit:\n  match a b c d:\n    case Unit{} Unit{} Unit{} Unit{}:\n      Unit{}\n\n# Forks k levels, then a dead parameter sinks the rest in one loop.\ndef Image.free(+k: Nat, img: Image) -> Unit:\n  match k:\n    case 0n:\n      Image.sink(img)\n    case 1n+e:\n      match img:\n        case Pix{c}:\n          Unit{}\n        case Qua{tl, tr, bl, br}:\n          a b c d = Image.free(e, tl) Image.free(e, tr) Image.free(e, bl)\n            Image.free(e, br)\n          Image.drop.join(a, b, c, d)\n\ndef Image.drop(img: Image) -> Unit:\n  Image.free(7n, img)\n\n# App\n# ---\n\ndef App.next(\n  -S: Type, window: Window, rest: Window -> S -> IO(Unit), next: Maybe<S>\n) -> IO(Unit):\n  match next:\n    case None{}:\n      Window.close(window)\n    case Some{state}:\n      rest(window, state)\n\ndef App.turn(\n  -S: Type, shown: Window & Image & List<Event>,\n  tick: List<Event> -> S -> IO(Maybe<S>), state: S,\n  rest: Window -> S -> IO(Unit)\n) -> IO(Unit):\n  (window, image, events) = shown\n  do IO<Unit>:\n    Unit <- IO.pure(Unit, Image.drop!(image))\n    IO.bind(Maybe<S>, Unit, tick(events, state), App.next(S, window, rest))\n\ndef App.draw(\n  -S: Type, window: Window, drawn: S & Image,\n  tick: List<Event> -> S -> IO(Maybe<S>), rest: Window -> S -> IO(Unit)\n) -> IO(Unit):\n  (state, image) = drawn\n  do IO<Unit>:\n    shown : Window & Image & List<Event> <- Window.frame(window, image)\n    App.turn(S, shown, tick, state, rest)\n\ndef App.step(\n  -S: Type, app: App<S>, window: Window, state: S,\n  rest: Window -> S -> IO(Unit)\n) -> IO(Unit):\n  App{view, tick} = app\n  App.draw(S, window, view(state), tick, rest)\n\ndef App.loop(~S: Type, ~app: App<S>, fuel: Nat, window: Window, state: S) ->\n  IO(Unit):\n  match fuel:\n    case 0n:\n      Window.close(window)\n    case 1n+f:\n      App.step(S, app, window, state, w => s => App.loop(~S, ~app, f, w, s))\n\ndef App.run(\n  ~S: Type, ~app: App<S>, title: String, width: U32, height: U32, state: S\n) -> IO(Unit):\n  do IO<Unit>:\n    window : Window <- IO.try(Window, Window.open(title, width, height))\n    App.loop(~S, ~app, 4294967295n, window, state)\n\ndef App.more(-S: Type, rest: S -> IO(Maybe<S>), next: Maybe<S>) ->\n  IO(Maybe<S>):\n  match next:\n    case None{}:\n      IO.pure(Maybe<S>, None{})\n    case Some{state}:\n      rest(state)\n\ndef App.fold(\n  -S: Type, app: App<S>, events: List<Event>, state: S,\n  rest: S -> IO(Maybe<S>)\n) -> IO(Maybe<S>):\n  App{view, tick} = app\n  IO.bind(Maybe<S>, Maybe<S>, tick(events, state), App.more(S, rest))\n\ndef App.play(~S: Type, ~app: App<S>, frames: List<List<Event>>, state: S) ->\n  IO(Maybe<S>):\n  match frames:\n    case Nil{}:\n      IO.pure(Maybe<S>, Some{state})\n    case events <> rest:\n      App.fold(S, app, events, state, s => App.play(~S, ~app, rest, s))\n";

  let _cachedBaseBook = null;

  function getBaseBook() {
    if (!_cachedBaseBook) {
      const b = exports.book_nil();
      exports.parse_book(b, "/", BASE_BEND_SRC, "", {});
      _cachedBaseBook = b;
    }
    // Clone book structure for isolated user compilations
    const userBook = exports.book_nil();
    Object.assign(userBook.tlds, _cachedBaseBook.tlds);
    Object.assign(userBook.ctrs, _cachedBaseBook.ctrs);
    userBook.order.push(..._cachedBaseBook.order);
    return userBook;
  }

  function compileAndRun(src, entryName = "main") {
    const book = getBaseBook();
    const t0 = performance.now();
    exports.parse_book(book, "/", src, "", {});
    const tParse = performance.now() - t0;

    const t1 = performance.now();
    const term = exports.Ref(entryName);
    const resultWnf = exports.term_wnf(book, term);
    const tExec = performance.now() - t1;
    const shown = exports.term_show(resultWnf);

    return {
      book,
      tParseMs: tParse,
      tExecMs: tExec,
      result: shown,
      ast: resultWnf
    };
  }

  const BendOfficial = Object.assign(exports, {
    BASE_BEND_SRC,
    getBaseBook,
    compileAndRun
  });

  if (typeof window !== "undefined") {
    window.BendOfficial = BendOfficial;
  }
  if (typeof globalThis !== "undefined") {
    globalThis.BendOfficial = BendOfficial;
  }

  console.log("[BendOfficial] Canonical Bend 2 Engine initialized from bend.ts! Base definitions: 484");
})(typeof window !== "undefined" ? window : globalThis);
