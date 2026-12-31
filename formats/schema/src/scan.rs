//! What a scanner finds in the finished files of a build, and how it is asked:
//! the command `scan` of protocol 0 (`formats/plugin/PROTOCOL.md`). The server's
//! own scan has the same form, without the disks around it.
//!
//! All of an answer is a claim. The core decides which files are asked about,
//! which kinds of proof count, and what follows from a finding.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Findings listed per file; the counts are of all of them.
pub const LIST_MAX: usize = 20;
/// Characters of one text.
pub const TEXT_MAX: usize = 200;
/// The answer's file with the [`Findings`], in the folder of the results.
pub const FINDINGS_FILE: &str = "findings.json";
/// The largest [`Findings`], as JSON.
pub const MAX_FINDINGS: u64 = 32 << 20;

/// `request.json` of the command `scan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scan {
    pub protocol: u64,
    /// `scan`.
    pub command: String,
    /// Where the answer goes.
    pub out: String,
    /// What the target processor can do, as the hardware profile names it.
    pub features: Vec<String>,
    /// The kinds of proof that the core accepts for [`Proof::guarded`].
    pub proofs: Vec<String>,
    pub files: Vec<AskedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedFile {
    /// Where it lies for the scanner.
    pub path: String,
    /// Its name in the result, for texts.
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FileType,
}

/// What the core read of the first bytes of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileType {
    /// An ELF file for x86.
    #[serde(rename = "elf-x86")]
    ElfX86,
    /// A static library, whatever is in it.
    #[serde(rename = "archive")]
    Archive,
}

/// One entry for each file of the request, in its order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Findings {
    pub files: Vec<Seen>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
// Nearly every entry is `Code`: a box would save nothing.
#[allow(clippy::large_enum_variant)]
pub enum Seen {
    Code {
        /// `file` is the `name` of the request.
        scan: ScanResult,
        /// One for each of `scan.violations`.
        origins: Vec<Origin>,
        /// There exactly when `scan.outside` is not 0. `Err`: the analysis of this
        /// file did not end, so nothing in it is proven.
        #[serde(skip_serializing_if = "Option::is_none")]
        proof: Option<Result<Proof, String>>,
    },
    /// An archive without x86 code.
    NoCode {},
    /// It cannot be read in full, and why, without its name.
    Unreadable { why: String },
}

/// One instruction the target cannot execute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Violation {
    pub address: String,
    pub instruction: String,
    pub needs: Vec<String>,
    /// Nearest preceding function symbol, when the binary has a symbol table.
    pub function: Option<String>,
    /// `unguarded` or `unknown`, and why, once the guard analysis ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// For the Rust hint (`swarog_hint`).
    #[serde(skip)]
    pub origin: Origin,
    /// Instructions this entry stands for (the guard analysis lists groups).
    #[serde(skip)]
    pub count: u64,
}

/// Result of scanning one file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanResult {
    pub file: String,
    pub instructions: u64,
    /// Number of instructions outside the target ISA.
    pub outside: u64,
    /// The first `LIST_MAX` of them.
    pub violations: Vec<Violation>,
    /// Instructions outside the target, counted per mnemonic.
    pub by_mnemonic: BTreeMap<String, u64>,
    /// The same instructions counted per missing feature set (`"lzcnt"`,
    /// `"avx2+fma"`): complete, unlike `violations`, so that exceptions are
    /// judged on every instruction.
    pub by_needs: BTreeMap<String, u64>,
    /// `tzcnt` encodings (F3 0F BC) on a target without BMI1: LLVM emits
    /// `rep bsf` this way for a nonzero input, where both agree. Reported,
    /// not counted as violations (as `plugins/swarog/tools/check-isa.sh` does).
    pub tzcnt_on_non_bmi: u64,
    /// `prefetchw` instructions of 64-bit code on a target without them:
    /// accepted as a hint (`isa::is_prefetchw_hint` of the doctor cites the
    /// manuals), not counted as violations.
    pub prefetchw_as_hint: u64,
    /// Places in executable sections that do not decode: data in code, or
    /// instructions newer than the decoder.
    pub undecodable: u64,
    /// Those of them that control flow reaches (`code::reached_unknown` of the doctor,
    /// as in the doctor): what they need is not checked. Object files are not
    /// linked, so no path is walked in them: their places are only counted,
    /// and whether they are code is not known. A returned program that links
    /// them is checked on its own.
    pub undecodable_reached: u64,
    /// Addresses of the first of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undecodable_reached_at: Vec<String>,
    /// The walk gave up (`code::WALK_MAX` of the doctor): not fully checked,
    /// and `undecodable_reached` may lack places.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub walk_cut: bool,
}

impl ScanResult {
    /// Whether what the file needs is not known in full.
    pub fn not_fully_checked(&self) -> bool {
        self.undecodable_reached > 0 || self.walk_cut
    }
}

/// Where the code of a finding comes from (`scan::origin` of the doctor), told by its symbol as the file
/// spells it (a demangled name no longer says whether it was Rust).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Rust,
    Precompiled,
    Other,
    #[default]
    NoName,
}

/// Instruction counts per missing feature set (the scan's `by_needs` keys).
pub type Counts = BTreeMap<String, u64>;

/// One group of instructions that was not proven.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub function: Option<String>,
    pub address: String,
    pub mnemonic: String,
    pub needs: Vec<String>,
    pub count: u64,
    /// `unguarded` or `unknown`.
    pub state: String,
    pub code: String,
    pub text: String,
    #[serde(default)]
    pub origin: Origin,
}

/// The answer of the analysis of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub outside: u64,
    /// Behind a proven test of what they need, by the kind of the proof: one of
    /// those that the core named (`Scan::proofs`).
    pub guarded: BTreeMap<String, Counts>,
    pub unguarded: Counts,
    pub unknown: Counts,
    /// Unproven instructions per reason code.
    pub reasons: BTreeMap<String, u64>,
    /// Unproven instructions per mnemonic.
    pub mnemonics: BTreeMap<String, u64>,
    /// CPU features the accepted instructions' tests prove.
    pub tests: Vec<String>,
    /// The first unproven groups.
    pub sites: Vec<Site>,
    /// Defects in the tests (`missing_os_check`, `wrong_feature_test`).
    pub findings: Vec<String>,
}

/// A text of the analysed file or about it: one line, not too long.
pub fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(TEXT_MAX).collect()
}
