//! Compiles `src/bits.S` three times, by the three ways a build script has to
//! an assembler: `cc` (what the `cc` crate calls for a GNU target), the
//! target's own gcc (what it calls for musl), and `as` by name.
use std::env::var;
use std::process::Command;

fn run(program: &str, args: &[&str]) {
    let status = Command::new(program).args(args).status().unwrap_or_else(|e| panic!("{program}: {e}"));
    assert!(status.success(), "{program} {args:?}: {status}");
}

fn main() {
    let out = var("OUT_DIR").unwrap();
    let wide = var("CARGO_CFG_TARGET_POINTER_WIDTH").unwrap() == "64";
    let (mode, as_mode) = if wide { ("-m64", "--64") } else { ("-m32", "--32") };
    // `RUSTC_LINKER` is the gcc of the target when it has one of its own.
    let gcc = var("RUSTC_LINKER").ok().filter(|l| l.ends_with("gcc")).unwrap_or_else(|| "gcc".to_string());
    let object = |name: &str| format!("{out}/{name}.o");
    let common = ["-O3", "-ffunction-sections", "-fdata-sections", "-fPIC", mode];
    for (name, compiler) in [("by_cc", "cc"), ("by_gcc", gcc.as_str())] {
        let (define, to) = (format!("-DNAME={name}"), object(name));
        run(compiler, &[&common[..], &[&define, "-o", &to, "-c", "src/bits.S"]].concat());
    }
    let text = format!("{out}/by_as.s");
    run("gcc", &[mode, "-E", "-P", "-DNAME=by_as", "src/bits.S", "-o", &text]);
    run("as", &[as_mode, "-o", &object("by_as"), &text]);
    let library = format!("{out}/libbits.a");
    run("ar", &["crs", &library, &object("by_cc"), &object("by_gcc"), &object("by_as")]);
    println!("cargo:rustc-link-search=native={out}");
    println!("cargo:rustc-link-lib=static=bits");
    println!("cargo:rerun-if-changed=src/bits.S");
}
