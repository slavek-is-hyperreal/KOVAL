# Build provenance and signatures

Status (2026-12-22): the first slice is implemented and deployed.
On a server with signing keys every finished build gets a signed statement, an entry in Koval's own
transparency log and a detached bundle next to the artifact;
`koval verify` checks it. What is not done yet is listed under
[Deferred](#deferred).

Every artifact Koval builds gets a provenance attestation: an in-toto
Statement with an SLSA Provenance v1 predicate, signed by the server with two
post-quantum signature schemes. The receiver verifies it with
`koval verify <artifact>` (`cli.md`).

## What is attested

The statement (`formats/provenance/src/statement.rs`) records:

| Where | What |
|---|---|
| `subject[0]` | the artifact file name (`<job>.tar.gz`) and its **SHA-384 and SHA-512** digests (CNSA 2.0 hash functions), keyed by algorithm id (`sha384`, `sha512`) |
| `externalParameters` | the source repository and the requested ref, the job type (normal, PGO instrument, PGO optimise), target, binary, package, CMake arguments, and, when there are any, the other options (`options`: the configure and make arguments and the source directory the build had, whether from the request, a recipe or `koval.toml`; submodules, binaries and SWARog of the request; `recipe.sha384`, the SHA-384 of the [recipe](koval-toml.md#recipes-a-kovaltoml-from-the-person-who-builds) of the request, whose text is not in the statement) |
| `resolvedDependencies` | the resolved commit (`gitCommit`); each fetched submodule with its URL and commit; the guest kernel and root filesystem images with their digests (`image:kernel`, `image:rootfs`); each plugin that took part (`plugin:<id>`, its version and the SHA-384 of its manifest, which lists all its files), a language plugin in place of `image:rootfs`; the merged PGO profile (`pgo-profile`) of an optimised build. URLs are recorded without credentials |
| `internalParameters.cacheKey` | the build cache key with its algorithm (`sha256` today, an identifier; see `crypto-inventory.md`) |
| `internalParameters.hardwareProfile` | SHA-384 and SHA-512 of the normalised hardware profile (the profile itself contains floating-point numbers, so only its digest is in the statement) |
| `internalParameters.toolVersions` | toolchain versions, only for host builds without guest images |
| `internalParameters.signing` | the signature context and the list of (algorithm, key id) pairs that sign this statement |
| `runDetails.builder` | builder id (`KOVAL_BUILDER_ID`, default `urn:koval:builder:koval-server`) and the server version |
| `resolvedDependencies`, `fetch:<name>` | each source of `[[fetch]]`: its address (`git+` in front of a repository) and the digest that was checked, `sha256`, `sha384`, `sha512` or `gitCommit` |
| `runDetails.metadata` | job id (`invocationId`), start and finish time |
| `runDetails.byproducts` | `koval:cache`: `built` or `cache_hit`; `koval:build-metadata`: the job's build metadata, i.e. the SWARog plugin identity and what it lowered (Rust and C/C++ builds; the scan is host-side, and so is the plugin identity of an image of the server; in the image of a language plugin that identity is the word of its publisher; the pass's own report is a claim from the build VM), the time-travel results (instants tested and the status of each run, claims from the build VM), the SWARog Ext link rules (each applied rule with the hashes of its files, every call site it changed or could not change, from the host's disassembly, and the oracle result, a claim from the build VM), the fetched submodules; `koval:guard`: the verdict of [KOVAL Guard](guard.md) on this very job, also when the artifact came from the cache, with the date of the data and the exceptions that were applied |

The build type is `urn:koval:build-type:v1`, defined by this table.

Not yet in the statement: the effective flags and
environment as separate fields (they are covered by the cache key), and the
input trust levels of the next section.

A statement is produced for both exits of a job: a fresh build and a build
served from the cache. A cache hit gets its own statement under its own job
id, with `cache_hit`. The job that first built the artifact is not named.
A cache hit comes only from the caller's own cache. Before signing, the cached archive is
hashed again and compared with its recorded digest; if it changed on disk, the
job is built anew.

## Canonical serialisation

The signed payload is the statement in **canonical JSON**: the subset of
RFC 8785 (JSON Canonicalization Scheme) that `formats/provenance/src/jcs.rs`
implements:

- object members sorted by name, compared as UTF-16 code units;
- no whitespace;
- strings with the shortest RFC 8785 escapes (`\"`, `\\`, `\b`, `\f`, `\n`,
  `\r`, `\t`, other control characters as `\u00xx`), everything else as
  literal UTF-8;
- numbers: **integers only**, with |n| <= 2^53. A number with a fraction or
  exponent is refused instead of formatted. In the build metadata
  (`koval:build-metadata`) such a number is recorded as its decimal text.

Within this subset the output is byte-identical to RFC 8785, so any
conforming implementation reproduces the payload. The verifier also refuses
a correctly signed payload that is not in canonical form.

## Signatures: post-quantum from the start


Background:

- On 2026-12-02 the NSA, CISA and ONCD urged an immediate move to
  post-quantum cryptography. They cited undisclosed findings that affect
  "some cryptography currently in use".
- On 2026-12-05 Anthropic and OpenAI issued a joint statement. It says the
  findings "do not affect NIST's post-quantum standards", and both companies
  moved their own migration to the first half of 2027.
- Neither primary text says which classical algorithms are affected.
- Separate research, which both companies and NIST describe as impractical,
  studies lattice schemes, including ML-DSA.

The NSA press release asks NSS owners to prioritise **CNSA 2.0**, to
inventory cryptographic dependencies, to prioritise quantum-resistant
**firmware and software signatures**, and to ensure **cryptographic
agility**. It does not name the affected algorithms either.

For signatures, CNSA 2.0 specifies ML-DSA-87 for general use and LMS/XMSS
for software and firmware signing. SLH-DSA is a NIST standard but is not
part of CNSA 2.0.

Decision: Koval uses **no classical-only signatures**. Each attestation
carries a **composite of two post-quantum signatures built on different
mathematics**.

| Slot | Algorithm | Standard | Why |
|---|---|---|---|
| 1 (always) | ML-DSA-87 | FIPS 204, CNSA 2.0 | Lattice-based, the CNSA 2.0 parameter set, small signatures, fast |
| 2 (default) | SLH-DSA-SHA2-256s | FIPS 205 | Hash-based and stateless; its security rests only on SHA-2, so a lattice break does not affect it. Safe to use as a software key on a busy server |
| 2 (CNSA 2.0 strict) | LMS (HSS), SHA-256/192 or SHA-256 | SP 800-208, CNSA 2.0 | Hash-based. It is **stateful**: reusing a one-time key breaks it, and SP 800-208 expects keys to be generated and used inside a hardware module. Offered only with an HSM that keeps the state |

Default policy: slots 1 and 2 (SLH-DSA). A CNSA 2.0 strict deployment
switches slot 2 to LMS on an HSM. Besides the policy and the keys that needs the
algorithm in the code (planned).

The SLH-DSA-256s signature is about 29 KB. That is acceptable for
attestations, which are produced once per build.


**Both signatures are required** (owner decision 2026-12-18): `koval verify`
refuses a statement or checkpoint when either the ML-DSA-87 or the SLH-DSA
signature is missing or does not verify. No elliptic-curve signature is
produced anywhere in this path.

### SLH-DSA parameter set: SHA2-256s

FIPS 205 offers, at security category 5, SHA2 or SHAKE as the hash and "s"
(small) or "f" (fast) trees:

| Set | Signature | Signing | Verifying |
|---|---|---|---|
| SLH-DSA-SHA2-256s (chosen) | 29,792 bytes | 2.38 s | 3.2 ms |
| SLH-DSA-SHA2-256f | 49,856 bytes | 0.24 s | 6.2 ms |

- **"s" over "f"**: Koval signs twice per build (statement and checkpoint),
  and a build takes minutes, so signing time hardly matters, while every
  bundle is stored and downloaded. 256s gives the smaller bundle.
- **SHA2 over SHAKE**: ML-DSA uses SHAKE (Keccak) internally. With
  SHA2-based SLH-DSA the two signatures rest on different mathematics
  (lattices vs. hashes) **and on different hash families** (Keccak vs. SHA-2),
  so one weakness in Keccak does not reach both.

If signing time ever becomes a problem (for example many small builds per
second), 256f is a key change for the owner to decide, not a format change.

### Envelope and algorithm agility

The statement is carried in a DSSE envelope with several signatures. Each
signature names its algorithm and its key id:

```json
{
  "payloadType": "application/vnd.in-toto+json",
  "payload": "<base64 of the canonical statement>",
  "signatures": [
    { "keyid": "koval:ml-dsa-87:sha384:<hex>", "alg": "ML-DSA-87", "sig": "<base64>" },
    { "keyid": "koval:slh-dsa-sha2-256s:sha384:<hex>", "alg": "SLH-DSA-SHA2-256s", "sig": "<base64>" }
  ]
}
```

- Signatures are over DSSE's pre-authentication encoding
  `"DSSEv1" SP len(type) SP type SP len(payload) SP payload`, so the payload
  type is signed too.
- Both schemes are used in **pure** mode (no pre-hash) with the FIPS 204/205
  context string `koval-dsse-v1`, and hedged (randomised) signing.
- The key id is `koval:<algorithm>:sha384:<hex SHA-384 of the public key>`;
  the hash that makes the id is named in it.
- The statement lists its own signers (`internalParameters.signing.signers`,
  algorithm and key id). The verifier requires the envelope's signatures to
  match that signed list exactly, so a signature cannot be stripped, or
  swapped for one made with another (even trusted) key, without detection.
- The verifier carries a policy listing the required algorithms (default:
  both of the above). Adding, replacing or retiring an algorithm is a policy
  and key change, not a format change.

### Keys

- Keys are created **only by an explicit admin command** on the server
  host, never at start-up (the installation wizard runs it for a new
  installation, and offers it to one without keys:
  [install.md](install.md#signing-keys)):
  `server admin provenance-keys generate` (refuses when active keys exist),
  `server admin provenance-keys rotate`, `server admin provenance-keys list`,
  `server admin provenance-keys revoke <keyid>...`
  ([Revoking a key](#revoking-a-key)); `--dir <directory>` overrides the
  location.
- Location: `KOVAL_PROVENANCE_KEYS_DIR`, default `provenance-keys/` next to
  the database (`KOVAL_DB`), i.e. in the server's data directory, never in
  the repository. The directory is mode 0700; each secret key is its own file
  with mode 0600, created with `O_EXCL` (never overwritten). The server
  refuses to sign with a secret file that group or others can read.
- What is stored: for ML-DSA-87 the 32-byte seed (FIPS 204 allows the seed
  as the private key); for SLH-DSA the 128-byte secret key. The commands print
  only key ids and the directory. Secret key types have no `Debug` or
  `Serialize` implementation and are wiped from memory on drop.
- `keys.json` in the same directory holds the public keys with their status
  ([Key states](#key-states)) and creation time. It is served at `GET /keys`
  without authentication (`api.md`).
- Rotation: `rotate` creates a new active pair and marks the old pair
  `retired`. Retired keys stay in `GET /keys` so that old bundles still
  verify; only active keys sign. The server reads the key directory at every
  signing, so a rotation needs no restart.
- The build sandbox never sees the keys: signing runs on the host after the
  artifact has been collected from the VM.
- Without keys, a build still finishes, unsigned, and the server logs that it
  is unsigned; `GET /build/{id}/provenance` then answers 404. With
  `KOVAL_PROVENANCE_REQUIRED=1` such a build fails instead. The same holds when
  signing fails for another reason.

### Key states

| `status` | The server | `koval verify` |
|---|---|---|
| `active` (also when absent) | signs with it | accepts its signatures |
| `retired` | signs nothing new with it | accepts its signatures and shows `retired` |
| `revoked` | does not sign with it | refuses every signature of it |
| anything else | does not sign with it | refuses every signature of it (it may be a later way of forbidding a key) |

- **Both slots are needed.** A bundle must carry a valid ML-DSA-87 **and** a
  valid SLH-DSA signature, each by a key that is not refused. Revoking one of
  the two keys is therefore enough to refuse everything that pair signed; the
  other key does not save it.
- **Revoked means all signatures, also old ones.** The time in a statement is
  written by whoever holds the key, and so is the log checkpoint that could
  otherwise show that a statement is older than the theft: it is signed by the
  same two keys, and there are no witnesses or consistency proofs yet. So
  genuine programs built before the theft are refused too. Build them again.
- When several entries of a list name one key id, the most restrictive status
  wins. An entry with only `keyid` and `"status": "revoked"` revokes the key.
- A key of an algorithm this version does not know, or whose id does not match
  its bytes, is skipped, and a key with an unknown status is refused; all are
  named in the result (`skipped_keys`). The rest of the list is used. A signature that needs such a key fails.

Contract for later versions, so that installed verifiers keep working: a key
list may gain members, but `keyid`, `alg`, `publicKey` and `status` stay
strings, and a key that must no longer be used always gets
`"status": "revoked"`, whatever else a later format says about it.

### Revoking a key

On the server host, when a secret key may have been copied:

1. If the host itself was broken into, stored build results cannot be trusted
   either, and a cache hit would get a fresh signature. Empty the build cache
   first, with the server stopped: `DELETE FROM user_cache;` in the server
   database (there is no command for this yet).
2. `server admin provenance-keys list`, then
   `server admin provenance-keys revoke <keyid>...`. A thief who read the key
   directory has every key in it, the retired ones too: revoke all of them.
   An unknown id changes nothing. At a terminal it asks first, behind a red
   frame: a revocation cannot be undone ([emergency.md](emergency.md)).
3. `server admin provenance-keys rotate` makes a new pair. Until then builds
   are unsigned, or fail with `KOVAL_PROVENANCE_REQUIRED=1`.
4. Give the users the new `GET /keys` document over a channel they trust, and
   say that older downloads must be built again.

How a verifier with a **pinned** key file learns of it:

- **A new key file always works.** It replaces the saved one, or the user sets
  `"status": "revoked"` on the entry.
- **The check when online.** With pinned keys and a configured server,
  `koval verify` also reads the server's `GET /keys` and marks the pinned keys
  that the server revokes, or lists with a status this version does not know.
  The answer can only take trust away: it
  never adds a key and never lifts a revocation. `koval job download` and
  `koval build --output` do the same before the file gets its name, and
  `--fetch-keys` keeps the revocations of `trusted-keys.json`. The output says whether the
  check happened (`revocations`); without a server, without a usable answer, or when
  the server's list does not name the keys that signed, it says
  `NOT CHECKED` and verification goes on with the file alone.
- **What this does not promise.** Whoever controls the server can hide a
  revocation; the check helps once the operator has the server back. What was
  seen online is not remembered: update the key file. Offline verification
  knows only what the file says.

### Bundle

The bundle (`application/vnd.koval.bundle.v1+json`) is stored as
`<job>.provenance.json` next to `<job>.tar.gz` and returned by
`GET /build/{id}/provenance`:

```json
{
  "mediaType": "application/vnd.koval.bundle.v1+json",
  "dsseEnvelope": { "payloadType": "application/vnd.in-toto+json", "payload": "...", "signatures": ["..."] },
  "log": {
    "treeAlg": "rfc6962-sha512",
    "leafIndex": 41,
    "treeSize": 42,
    "auditPath": ["<hex>", "..."],
    "checkpoint": { "payloadType": "application/vnd.koval.log-checkpoint.v1+json", "payload": "...", "signatures": ["..."] }
  }
}
```

The checkpoint payload is the canonical JSON of
`{"origin": <builder id>, "treeAlg": "rfc6962-sha512", "treeSize": n, "rootHash": "<hex>"}`,
signed exactly like a statement (both algorithms).

### Transparency log

Koval keeps its own append-only Merkle log of statement digests (roadmap
decision "Own transparency log, crypto-agile"), in the server database
(`transparency_log`, `log_checkpoints`):

- **Entry** (leaf data): the ASCII text `sha512:<hex SHA-512 of the statement
  payload bytes>`; the algorithm is part of the entry.
- **Tree**: RFC 6962 / RFC 9162 tree hashing with SHA-512 instead of SHA-256
  (tree algorithm id `rfc6962-sha512`): leaf hash `SHA-512(0x00 || data)`,
  node hash `SHA-512(0x01 || left || right)`. The tree is hash-only; it
  contains no signature.
- **Append**: under the database lock and a transaction, so indices are
  dense from 0 even with concurrent builds. Rows are never changed.
- **Checkpoint**: after each append the server signs the tree head at the new
  size with both keys; the newest one is public at `GET /log/checkpoint`.
- **Inclusion proof**: the RFC 9162 audit path of the entry in the tree at
  that size, returned in the bundle and checked by `koval verify` (RFC 9162
  section 2.1.3.2) against the signed checkpoint root.

## Verification: `koval verify`

`koval verify <artifact> [--bundle <file> | --job <id>] [--keys <file> | --fetch-keys] [--project <url>] [--commit <sha>] [--json]`
(`cli.md`) runs the checks in a fixed order and reports each one it ran; a bundle
or statement signature that cannot be used ends the run early:

1. `statement.signature.ML-DSA-87` and `statement.signature.SLH-DSA-SHA2-256s`:
   exactly one signature of each algorithm, by a trusted key of that
   algorithm that is active or retired ([Key states](#key-states)), valid over
   the PAE.
2. `statement.format`: an in-toto v1 statement with an SLSA v1 predicate, in
   canonical form.
3. `statement.signers`: the envelope's signatures are exactly the signed
   signer list.
4. `artifact.digest`: the file's digests equal the subject digests (a `sha256`
   alone is never enough).
5. `checkpoint.signature.*`: both signatures on the log checkpoint.
6. `log.inclusion`: the statement's entry proves into the checkpoint root at
   the checkpoint's size.

After these, the statement is compared with what the caller requires
(`statement.job`, `statement.project`, `statement.ref`, `statement.commit`;
exit 20, `KV-V0001`): a valid signature alone does not say which project or
commit was built. `verify` compares the job of `--job` and the values of
`--project` and `--commit`; the downloads require the requested job, and
`build --output` also the project, the ref and a full commit hash it sent
(`cli.md`, "Required values"). A cache hit's statement names its own job.

Keys are **pinned** (`--keys`, or `trusted-keys.json` next to the CLI config
file) or **fetched** (`--fetch-keys`, `GET /keys` of the configured server,
trusted for that run only); the output says which, and each signature check
shows the state of its key (`key_state` in `--json`). With pinned keys the
server is asked for revocations ([Revoking a key](#revoking-a-key)). A key
list entry that cannot be used is skipped and named. Failures exit with code 20 and a stable
code: `KV-V0002` signature missing, `KV-V0003` signature invalid, `KV-V0004`
digest mismatch, `KV-V0005` untrusted, revoked or mismatched key id, `KV-V0006` log
proof invalid, `KV-V0007` malformed bundle; `KV-V0008` (exit 2) when there are
no keys to verify with. With `--json` the error document carries all checks
in `details`.

`koval job download` and `koval build --output` run the same checks with the
pinned keys before the file gets its name, and remove a file that fails them,
also one signed with a key that the server or the key file revokes. They ask
for revocations as `verify` does and say `NOT CHECKED` when that fails.
Without pinned keys they say that the signature was not verified; they do not
fetch keys. See "Downloading a result" in `cli.md`.
The install script (`api.md`, section 8) runs `koval verify` when keys are pinned, and otherwise says that the
signature was not checked.

To verify without Koval's code, a third party needs: base64, the DSSE PAE,
ML-DSA-87 and SLH-DSA-SHA2-256s verification with context `koval-dsse-v1`,
SHA-384/512, and the RFC 9162 inclusion check with SHA-512.

## Libraries

| Crate | Version | Licence | Used for |
|---|---|---|---|
| `fips204` | 0.5.2 (pinned `=`) | MIT OR Apache-2.0 | ML-DSA-87, only the `ml-dsa-87` feature |
| `fips205` | 0.5.0 (pinned `=`) | MIT OR Apache-2.0 | SLH-DSA-SHA2-256s, only the `slh-dsa-sha2-256s` feature |
| `sha2` | 0.10 (already used) | MIT OR Apache-2.0 | SHA-384, SHA-512 |

Why these:

- **Pure Rust, no `unsafe`, no heap allocation**, final FIPS 204 / 205
  (August 2024). Both document constant-time key generation and signing
  (a claim of the authors, not checked by us; no branch, loop bound or memory index on secret data; ML-DSA's rejection
  sampling varies only the number of attempts) and ship a dudect harness for
  statistical timing tests.
- **Known-answer tests**: both crates test against the NIST ACVP vectors;
  Koval's own tests re-run the ACVP key-generation vectors for the two
  parameter sets it uses (`formats/provenance/tests/vectors/acvp-keygen.json`).
- They use `sha2` 0.10, which the workspace already has, and add `sha3` 0.10
  and `rand_core` 0.6. RustCrypto `ml-dsa` 0.1 / `slh-dsa` 0.2 (also pure
  Rust, MIT/Apache-2.0) would add a second generation of `sha2`, `digest`,
  `signature` and `rand_core`.
- **Not audited**: the RustCrypto crates state that they were never
  independently audited; `fips204` / `fips205` mention no audit. This is the
  main residual risk of this slice. `fips204` must stay at 0.5.2 or later:
  0.5.1 fixes GHSA-qm6h-6xvj-x26r and GHSA-76g4-mq38-7mcv, and 0.5.2 fixes
  RUSTSEC-2026-0707 (branches on secret values on some targets; release builds
  for x86_64 were not affected according to the advisory).
- `aws-lc-rs` (ISC / Apache-2.0) has a FIPS 140-3 validated module and
  ML-DSA, but version 1.20 exposes **no SLH-DSA**, and it builds C code
  (not pure Rust; the FIPS module also needs CMake and Go). KOVAL's outgoing TLS uses it already. It remains the candidate for a FIPS-validated
  ML-DSA slot.

Both signature slots sit behind the `Signer` trait
(`formats/provenance/src/keys.rs`), so a validated module or an HSM can replace a
software key without changing the format. Executive Order 14412 asks covered
contractors to use FIPS-validated modules, including the PQC standards, by
2030-12-31; until then the choice of library is an owner decision
(`roadmap.md`).

## Measurements

Measured on the development machine (Core i5-3450, release build, one thread; test
`measure_signing_time_and_bundle_size` in `formats/provenance/tests/provenance.rs`):

| What | ML-DSA-87 | SLH-DSA-SHA2-256s (used) | SLH-DSA-SHA2-256f (comparison) |
|---|---|---|---|
| Key generation | 0.7 ms | 380 ms | not measured |
| Signing 4 KiB (mean of 5) | 1.2 ms | 2.38 s | 0.24 s |
| Verifying | not measured alone | 3.2 ms | 6.2 ms |
| Signature | 4,627 bytes | 29,792 bytes | 49,856 bytes |
| Public key | 2,592 bytes | 64 bytes | 64 bytes |

Whole bundle (statement and checkpoint, both algorithms, a log of 1,000
entries): **4.8 s to sign, 7.7 ms to verify, 97,055 bytes** as compact
JSON (base64 adds a third to the signatures). Almost all the signing
time is SLH-DSA. The CPU (Core i5-3450) has no SHA instructions; newer CPUs
are expected to be faster. A cache hit is signed too, so it also costs about
5 s on this machine.

## Deferred

- **Consistency proofs** between checkpoints, witnesses/gossip, and a public
  read API for log entries; old checkpoints are not yet countersigned after a
  key rotation.
- **Official signature known-answer vectors** (ACVP sigGen / sigVer): the
  published crates ship only the key-generation vectors offline; signature
  correctness is covered by round trips and the crates' own upstream suites.
- The hardware-profile digest is taken over the server's own JSON form of the
  normalised profile (it contains floating-point numbers), not over canonical
  JSON, so a third party cannot recompute it from the profile alone.
- **A revocation signed by a key kept offline**, so that it can be handed on
  by anyone and cannot be hidden by the server, and remembering on the client
  what was seen online. Signing it with the other slot would not help: both
  secret keys lie in the same directory.
- **LMS on an HSM** for a CNSA 2.0 strict deployment; FIPS 140-3 validated
  module; hardware-protected keys.
- Input trust levels and the effective flags as
  explicit statement fields; signed guest images; the `.note.koval` link;
  the CBOM.
- Statements of jobs finished before this feature are not signed
  retroactively.
- SHA-384/512 for the cache key and the image digests (still `sha256`,
  labelled as such).

## Verifying what we download: trust levels

Context (December 2026): the NSA advisory and the OpenAI/Anthropic joint
statement report weaknesses in widely used public-key mechanisms. KOVAL
treats **256-bit elliptic curves** (P-256, Curve25519/Ed25519, secp256k1) as
**broken for our threat model**, and P-384 as interim only.

That does not mean refusing upstream releases signed with those keys. Most
projects sign with one key (often Ed25519, or Sigstore, which uses P-256), and
nobody will re-sign every release. Forging such a signature still costs a
targeted, expensive attack. So a weak signature is still checked (it stops
casual tampering and broken mirrors), it is just **never the only thing** we
rely on, and every artifact records how it was verified.

Levels are not recorded by the software yet: what rules 1 and 4 say about the
provenance, the panel and `koval.toml` is planned ([Deferred](#deferred)).

| Level | Meaning | Examples of evidence |
|---|---|---|
| `strong` | A signature we still trust | ML-DSA / SLH-DSA; RSA ≥ 3072 (OpenPGP, Authenticode); P-384 / P-521 |
| `pinned` | A weak or missing signature, plus a sha256 pinned at first fetch and confirmed by a second, independent channel | Ed25519 or Sigstore signature + GitHub API digest + hash recorded in our image/tool manifest |
| `weak` | Only a 256-bit EC signature or only one channel (TLS + published checksum) | Sigstore attestation alone; `SHA256SUMS` from the same release page |
| `none` | Nothing beyond size | old releases with no signature or digest |

Rules:

1. **Pin on first fetch.** Every downloaded tool or image gets its sha256
   recorded in a manifest in KOVAL's data directory (and in the build's
   provenance). Later fetches must match it byte for byte, so an attacker who
   breaks a key later cannot swap an artifact we already have.
2. **Prefer the strongest available signature.** When a project offers
   several (for example an RSA-4096 archive key next to an Ed25519 release
   key, as Debian does), verify against the strong one.
3. **Two channels for anything below `strong`.** For example the release
   page checksum *and* the GitHub API asset digest *and* a transparency-log
   entry; they share less infrastructure than one page does.
4. **Level is visible, not blocking by default.** The build provenance lists
   each input's level; `koval verify` and the panel show it. Policy can
   require a minimum level for a project (`[provenance] min_input_level`),
   with exit code 5 (policy refusal) when not met.
5. **Reproduce when it matters.** For inputs that stay `weak` or `none` and
   matter (compilers, guest kernel), rebuilding from a signed source tag is
   the upgrade path.
6. **Our own signatures are post-quantum** (below); classical keys we
   control (e.g. Keycloak token keys) are P-384 with fast rotation.

Current inputs (2026-12-18):

| Input | Signature | Level |
|---|---|---|
| Linux 6.18 guest kernel | kernel.org OpenPGP, Greg Kroah-Hartman, RSA-4096 | `strong` |
| Debian 13 rootfs | archive signing keys RSA-4096 (the Ed25519 release key is not relied on) | `strong` |
| Rust toolchain in guest image | Rust release key, RSA-4096 | `strong` |
| Intel SDE (test oracle) | Authenticode, Intel RSA-4096 cert / Sectigo RSA-3072 CA | `strong` |
| Firecracker / jailer 1.19 | `SHA256SUMS` from the GitHub release only, pinned | `weak` |
| LLVM 19–23 (SWARog dev/test only) | Sigstore (P-256) + GitHub API digest; LLVM 22 also Ed25519 OpenPGP; pinned | `pinned` |
| LLVM 16–18 (SWARog dev/test only) | none (size only), pinned locally | `none` |

The weak ones are developer tools for SWARog's version matrix, not inputs
of user builds, except Firecracker, which runs on the host; it is a
candidate for building from its signed source tag.

## Cryptographic bill of materials (planned)

EO 14412 §5(d) has CISA define the minimum elements of a cryptographic bill
of materials (CBOM). A build server can see what goes into a binary.
Planned: emit a CBOM (CycloneDX `cryptographic-asset` components) per
artifact, listing crypto libraries and versions resolved from the lockfile.
Reference it from the provenance predicate. Align the fields with the CISA
guidance once it is published.

## Isolation

The build runs in a Firecracker microVM per job, as described in
`plugins.md`. The signing key, the database and the artifacts of other jobs
are never reachable from inside it. Only the declared outputs leave the VM,
through the single collect channel, and they are signed after collection.
