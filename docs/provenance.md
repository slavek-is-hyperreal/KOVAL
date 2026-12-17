# Build provenance and signatures (design, draft)

Status: design for the `dev` branch, not implemented yet.

Every artifact Koval builds gets a provenance attestation: an in-toto
Statement with an SLSA Provenance v1 predicate, signed by the server. The
receiver verifies it with `koval verify <artifact> <attestation>`.

## What is attested

The SLSA predicate records:

- the source repository and resolved commit SHA;
- the build plugin id, version and image digest (see `plugins.md`);
- the hash of the hardware profile (KHP) and of the effective build
  configuration (flags, features, environment);
- toolchain versions, the build mode (normal, PGO instrument, PGO optimize)
  and the PGO profile hash;
- start and finish times, and the cache status (built, or served from
  cache with the id of the original build).

The subject is the SHA-384 and SHA-512 digest of each artifact file (CNSA 2.0 hash functions). A SHA-256 digest is kept only as a non-security identifier for existing clients.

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
mathematics**. The verifier policy decides which of them are required.

| Slot | Algorithm | Standard | Why |
|---|---|---|---|
| 1 (always) | ML-DSA-87 | FIPS 204, CNSA 2.0 | Lattice-based, the CNSA 2.0 parameter set, small signatures, fast |
| 2 (default) | SLH-DSA-SHA2-256s | FIPS 205 | Hash-based and stateless; its security rests only on SHA-2, so a lattice break does not affect it. Safe to use as a software key on a busy server |
| 2 (CNSA 2.0 strict) | LMS (HSS), SHA-256/192 or SHA-256 | SP 800-208, CNSA 2.0 | Hash-based. It is **stateful**: reusing a one-time key breaks it, and SP 800-208 expects keys to be generated and used inside a hardware module. Offered only with an HSM that keeps the state |

Default policy: slots 1 and 2 (SLH-DSA). A CNSA 2.0 strict deployment
switches slot 2 to LMS on an HSM. That is a policy and key change only.

The SLH-DSA-256s signature is about 29 KB. That is acceptable for
attestations, which are produced once per build.

### Algorithm agility

The signature envelope is a DSSE envelope with several signatures. Each
signature names its algorithm and its key id:

```json
{
  "payloadType": "application/vnd.in-toto+json",
  "payload": "<base64 statement>",
  "signatures": [
    { "keyid": "koval:mldsa87:<sha256 of public key>", "alg": "ML-DSA-87", "sig": "<base64>" },
    { "keyid": "koval:slhdsa256s:<sha256 of public key>", "alg": "SLH-DSA-SHA2-256s", "sig": "<base64>" }
  ]
}
```

The verifier carries a policy listing the required algorithms (default: both
of the above). Adding, replacing or retiring an algorithm is a policy and
key change, not a format change.

### Keys

- Server signing keys are generated at first start. They are stored outside
  the build sandbox with mode 0600, and the sandbox never sees them.
- Public keys are published at `GET /keys`. The verifier pins them by key id.
- Rotation: new keys sign alongside old ones for an overlap period.

### Libraries

Executive Order 14412 defines PQC as NIST-approved FIPS algorithms. It also
asks the FAR Council to require covered contractors to comply with FIPS,
including the PQC standards, by 2030-12-31, and NIST to speed up
Cryptographic Module Validation Program (CMVP) validations. For companies
that sell to the U.S. government, a **FIPS 140-3 validated module** is
therefore the safer basis.

- Preferred: `aws-lc-rs` (Apache-2.0/ISC). It is a Rust binding to AWS-LC,
  whose FIPS module is CMVP-validated and includes ML-DSA and ML-KEM. Check
  the validated version and certificate scope at implementation time.
- Fallbacks without validation: RustCrypto `ml-dsa`, `slh-dsa` and
  `lms-signature` (Apache-2.0/MIT, pure Rust).
- Both signature slots sit behind a `Signer`/`Verifier` trait, so the
  module can be swapped without touching the format. The attestation
  records which module and version produced each signature.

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
