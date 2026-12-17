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

The subject is the SHA-256 and SHA-512 of each artifact file.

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

Decision: Koval uses **no classical-only signatures**. Each attestation
carries a **composite of two post-quantum signatures built on different
mathematics**. Both must verify.

| Slot | Algorithm | Standard | Why |
|---|---|---|---|
| 1 | ML-DSA-87 | FIPS 204 | Lattice-based, the highest parameter set, small signatures, fast |
| 2 | SLH-DSA-SHA2-256s | FIPS 205 | Hash-based; its security rests only on SHA-2, so a lattice break does not affect it |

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

The libraries must be pure Rust (or have audited bindings) under a
permissive licence. Candidates are RustCrypto `ml-dsa` and `slh-dsa`
(Apache-2.0/MIT) and `aws-lc-rs` (ML-DSA; Apache-2.0/ISC), which offers a
FIPS-validated core. The choice is made at implementation time, after
checking maturity. Both signature slots sit behind a `Signer`/`Verifier`
trait, so the library can be replaced without touching the format.

## Isolation

The build runs in a Firecracker microVM per job, as described in
`plugins.md`. The signing key, the database and the artifacts of other jobs
are never reachable from inside it. Only the declared outputs leave the VM,
through the single collect channel, and they are signed after collection.
