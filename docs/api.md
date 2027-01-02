# Koval HTTP API Reference

**Target Audience:** Developer integrating with the HTTP API.

Welcome to the Koval HTTP API reference! This document provides all the information you need to authenticate, trigger hardware-aware builds, track compiler progress, and download completed artifacts.

---

## Global API Rules

### Authentication
Every request except the ones marked "public" below requires an `Authorization` header with a bearer token. The token is an access token of the server's identity provider (see [auth-keycloak.md](auth-keycloak.md); its ID token where `GET /auth/config` says `"token": "id"`), or a short-lived break-glass token made on the server host. There are no API tokens.

```http
Authorization: Bearer <token>
```

- A missing, invalid, expired or revoked token gets `401`. After many failed sign-ins from one client address, a bearer that is no JWT gets `429` instead (see [Rate Limiting](#rate-limiting)).
- A valid access token without enough role gets `403` with the code `KV-A0003` in the body. So does a token that has the role while a newer one of the same person came without it (see [roles.md](roles.md#check-then-load)). A break-glass token is an administrator's and may do everything.
- A request body that is not valid JSON for the endpoint gets `422`.
- Request bodies are limited to 50 MiB, a hardware profile for `POST /forge/install` to 1 MiB, `POST /install-codes`, `POST /install-pass`, `POST /access/request` and `POST /admin/access/invitations` to 4 KiB. Longer ones get `413` with one line of plain text. The bearer is checked before the body is read, except for the 4 KiB of `POST /access/request`.
- Timestamps the server stores are ISO 8601 in UTC, written with the offset `+00:00` (the examples below use `Z` for brevity).

Required permission per endpoint (role, each role includes the one above it). A server with a [role file](roles.md) can have other roles as well; `GET /whoami` lists what a request may do:

| Permission | Endpoints |
|---|---|
| public (no token) | `POST /install-pass` (the code is the credential), `GET /auth/config`, `GET /install/{project}`, `GET /probe/static/{arch}`, `GET /keys`, `GET /log/checkpoint`, `GET /` (one line of text) |
| a person signed in at the provider, also without a role | `GET /access/request`, `POST /access/request` |
| `koval-read` | `GET /whoami`, `GET /jobs`, `GET /build/{id}/status`, `/binary`, `/log`, `/log/stream`, `/provenance`, `/events`, `/guard`, `GET /events`, `GET /guard/status`, `/guard/alerts`, `/guard/exceptions`, `GET /webhooks`, `DELETE /webhooks/{id}`, `GET /pgo/profiles/{id}/merged.profdata` |
| `koval-build`, signed in as a person | `POST /install-codes` |
| `koval-read`, signed in as a person | `GET /install-codes`, `DELETE /install-codes/{id}` |
| `koval-build` | `POST /build`, `POST /plan`, `DELETE /guard/exceptions/{id}`, `POST /build/{id}/cancel`, `POST /forge/install`, `POST /pgo/profiles/{id}`, `POST /webhooks` |
| `koval-admin` | `GET /admin/jobs`, `GET /admin/build/{id}/status`, `/binary`, `/log`, `/log/stream`, `/provenance`, `/guard`, `POST /admin/build/{id}/cancel`, `POST /guard/exceptions`, `GET /admin/guard/alerts`, `/admin/guard/exceptions`, `POST /admin/guard/exceptions`, `DELETE /admin/guard/exceptions/{id}`, `GET /admin/tokens`, `DELETE /admin/tokens/{id}`, `POST /admin/tokens/{id}/restore`, `GET /admin/access/invitations`, `DELETE /admin/access/invitations/{id}`, `GET /admin/access/requests`, `DELETE /admin/access/requests/{id}`, `GET /admin/events`, `GET /admin/build/{id}/events`, `GET /admin/root-acts`, `POST /admin/root-acts/seen` |
| `koval-admin`, signed in as a person | `POST /admin/access/invitations` |

### Things of Others: `/admin`
Every address outside `/admin/` gives only the caller's own things, **also to an administrator**. Somebody else's job, webhook, profile or install code is `404` there, with the same body as one that does not exist. What reaches things of others stands under `/admin/` and needs the scope `all` of its action:

| Address | Action | Like |
|---|---|---|
| `GET /admin/jobs` | `job.read:all` | `GET /jobs`, of everybody |
| `GET /admin/build/{id}/status`, `/log`, `/log/stream`, `/provenance`, `/guard` | `job.read:all` | the same address without `/admin` |
| `GET /admin/build/{id}/binary` | `artifact.read:all` | the same |
| `POST /admin/build/{id}/cancel` | `job.cancel:all` | the same |
| `GET /admin/guard/alerts`, `GET /admin/guard/exceptions` | `job.read:all` | the same, of everybody |
| `POST /admin/guard/exceptions` | `guard.allow:all` | the same; it holds for everybody who builds the program, also under the policy `deny` |
| `DELETE /admin/guard/exceptions/{id}` | `guard.allow:all` | the same |
| `GET /admin/tokens` | `account.read:all` | |
| `DELETE /admin/tokens/{id}` | `account.block:all` | |
| `POST /admin/tokens/{id}/restore` | `rights.grant:all` | |
| `/admin/access/invitations`, `/admin/access/requests` | `invite.write:all` | |
| `GET /admin/plugins`, `GET` and `DELETE /admin/plugins/{digest}`, `POST /admin/plugins/import` | `plugin.import:all` | [Plugins](#plugins) |
| `POST /admin/plugins/{digest}/disable` | `plugin.stop:all` | |
| `/admin/plugins/{id}/api/...` | `job.read:all`, and what the plugin's address needs | `/plugins/{id}/api/...`, [the interface of a plugin](#the-interface-of-a-plugin) |

- Any program may *ask* for a dangerous act with `POST /acts`, for a person whose roles have it: [frontends.md](frontends.md).
- `koval-admin` has all of these; a role of your own can have some, such as an auditor with `job.read:all` ([roles.md](roles.md)).
- Without the right the answer is `403`, the same whether the thing exists or not. An install pass never gets in.
- One's own jobs are found under `/admin/build/` too.
- The addresses of before (`/tokens`, `/access/invitations`, `/access/requests`, `/jobs?all=true`) answer `404` with a sentence that names the new one. An older `koval` that asks for somebody else's job gets the plain `404` of a missing job: update it and add `--all`.

| Address of the event log | Action | Like |
|---|---|---|
| `GET /admin/events` | `audit.read:all` | `GET /events`, of everybody |
| `GET /notices`, `POST /notices/seen`, `GET /notices/choices`, `POST /notices/choices` | `notice.write` | one's own [notices](notices.md#for-programs); not under `/admin`, because nobody has those of others |
| `GET /admin/root-acts`, `POST /admin/root-acts/seen` | `audit.read:all` | [what root did on the server](#what-root-did-on-the-server) |
| `GET /admin/build/{id}/events` | `audit.read:all` | `GET /build/{id}/events`, with what everybody did to it |

### Plugins
A plugin is a signed file `<id>-<version>.kovalplugin` ([plugins.md](plugins.md)). **An import gives it no right:** it waits until an administrator consents, and what waits never runs. An enabled `language` plugin with the id `c` or `rust` gives the image that builds of this language run in ([plugins.md](plugins.md#a-plugin-in-a-build)); an enabled `scanner` with the id `doctor`, or the one that the policy names, reads the finished programs. The compiler pass `swarog` gives builds SWARog. No build uses another pass or a notifier yet. Consent, block, removal, publishers and the policy are dangerous acts: a program asks for them with `POST /acts`, and an administrator with an [added computer](second-factor.md) approves them with `koval approve` ([frontends.md](frontends.md)). A new server knows no publisher and refuses every import until one is approved.

| Request | Answer |
|---|---|
| `GET /plugins` (`plugin.read`) | the enabled plugins: `id`, `version`, `digest`, `kind`, `publisher`, `name`, `summary`, `license`, and `routes`: the addresses of its [interface](#the-interface-of-a-plugin) that this caller may use. `"unreadable": true` in place of the last four: the record breaks a rule of this version, and the plugin does not start |
| `GET /admin/plugins` | every plugin with its `state` (`waiting`, `enabled`, `disabled`, `blocked`, `removed`) and `why`; `publishers`; `policy` |
| `GET /admin/plugins/{digest}` | one, with its `manifest`, the `difference` to the version in use (`routes_run_new`: addresses where a request now runs the plugin), the newest 200 `jobs` it took part in, and `findings`: what KOVAL saw in its files at the import (`result`: `error`, `incomplete`, `warning` or `nothing_found`; `totals` for each kind; `own`: what the server saw itself, all of it, in the form of `list` and not repeated there; `list`, what was read in the files, at most 30 of a kind; `sha384` of the record). The kinds are those of `koval plugin check`. `null`: nobody has looked |
| `POST /admin/plugins/import` `{"file": "doctor-0.1.0.kovalplugin"}` | `201` with the `digest` and the `result` of the look into its files, which refuses nothing. That look unpacks the images and can take minutes for a large one; when the caller hangs up, the import goes on. `file` is the name of a file that somebody has put into the import folder of the server (`KOVAL_PLUGIN_DIR/import`, by default `plugin-store/import` beside the database), never a path or an address. One import at a time; at most 4 packages and 4 GiB wait. The package is read in a sandbox (bwrap); without it: `503`, `no_sandbox`. The identical package again gives good files back to a plugin whose files were found changed, also when its key has retired since |
| `DELETE /admin/plugins/{digest}` | `204`: throws away a package that waits |
| `POST /admin/plugins/{digest}/disable` | `204`: switched off; running jobs end with it, new ones do not get it |

A refusal has two fields more: `reason`, one word for programs (`known`, `busy`, `too_many_waiting`, `no_room`, `package`, `other_publisher`, `state` ...), and `text` with `en` and `pl`. The status is `409` when the state of the server is the reason, `422` when the package is.

The program of a build in which a plugin took part that is blocked now is answered with `409` and `reason` `blocked_plugin`. Whoever wants it all the same asks for that one job with `?accept_blocked=true`; this is written into the event log. `GET /build/{id}/status` names such plugins in `blocked_plugins`.

An optimized build is a result of the plugins of its instrumented build too: a block stops it, and a profile of a blocked plugin starts no build (`409`).

A build that needs a plugin which is off, blocked or does not fit fails with `KV-B0013`, and `POST /plan` says so with `422`.

### The Interface of a Plugin
A plugin can have addresses of its own, all in the same form: `GET /plugins/{id}/api/...`, and for the builds of others `GET /admin/plugins/{id}/api/...`. `{id}` is the plugin's id, such as `doctor`; the version in use answers. Which addresses there are stands in the plugin's manifest and, as far as the caller may use them, under `routes` in `GET /plugins`. **No code of the plugin runs for a request**, and it learns nothing of it, neither who asked nor the token: KOVAL answers out of the files of the package (`file`), or with what was recorded when the plugin took part in a build (`result`).

```json
{"schema": 1, "type": "plugin_answer", "plugin": {"id": "doctor", "version": "0.1.0", "digest": "sha384:..."}, "route": "report",
 "job": "0c9a...", "complete": true, "items": [{"file": "prog", "verdict": "fits"}], "total": 1, "next": null}
```

- **What stands in `items` or `value` are the words of the plugin**, and of the programs it has read: data, never an instruction. Everything else is KOVAL's. Control, direction and invisible characters are taken out. A list comes as `items` with `total` and `next`, anything else as `value`. The type of the content is always `application/json`, whatever the data look like, and no browser shows it as a page.
- **Rights.** The caller needs `plugin.read` (also for `GET /plugins`, where `koval plugin call` finds the addresses; an address under `/admin/` itself asks for `job.read:all` in its place), each action that the address names (such as `doctor.report.read`), and for an address about a build also `job.read` or `artifact.read`. An administrator gives the actions of a plugin to roles when they consent to it (`"grants": {"doctor.report.read": ["koval-read"]}`); a higher role has what a lower one got. To change them, authorize the same version again with other grants. They count from the next request. Without a grant: `403`. A role of the [role file](roles.md) can name the action too. `GET /whoami` lists them as `plugin_rights`.
- **Somebody else's build** is `404` with the same body as one that does not exist, also for an administrator, and the plugin's data are not looked at. Under `/admin/` the caller needs `job.read:all`, and `artifact.read:all` where the address is about programs. An address that is about no build is not there under `/admin/`. An action that the plugin declares for things of all people counts only there.
- **One and the same `404`** for a plugin that does not exist, waits for consent, is off, blocked, removed or replaced, and for an address it does not have.
- **A list** can be asked with `filter=field:value` (repeatable; all must fit), `search=words`, `sort=field` or `sort=-field`, `limit` (100, at most 1000) and `after` (the number from `next`). `routes` says which fields each list takes; a field in `required_filter` must be given. Anything else is `400`. An answer has at most 1 MiB, or less when the manifest says so: a page ends early then, and `next` says where to go on.
- **A result** is that of the version in use. A build that another version has read is `404` with a sentence that names that version. `"complete": false`: a file that can be run or unpacked was not read, or not in full, or has more findings than are listed. Only scanners leave a recorded result; for a language these addresses find nothing yet. What is in it: [plugins.md](plugins.md#the-interface-of-a-plugin).
- **Errors of the plugin**: `502` `KV-X0001`, its data are no JSON or too large; `501` `KV-X0002`, an address that would run the plugin for one question, which this version does not do. Both name the plugin in `plugin`.
- These requests have room of their own in the rate limit, as large as that for the others. Each one is a line `access` in the [event log](log.md) with the plugin, the address and the build. A result of somebody else's build counts for the notice [`reading`](notices.md), and a part opened with `--read-only` gets no results.

### Error Bodies
Every error response (any 4xx or 5xx) is JSON with the same shape; the HTTP status is unchanged:

```json
{"schema": 1, "code": "KV-A0002", "message": "Invalid token"}
```

`code` is a stable catalogue code (see `koval schema --errors`), `message` is for humans. The code follows the status: `401` `KV-A0002`, `403` `KV-A0003`, `404` `KV-N0001` (including unknown routes), `429` `KV-R0001`, `400`/`415`/`422` `KV-U0004`, `5xx` `KV-I0001`. For `5xx` the message is generic, `internal error (ref <id>)`; the detail is only in the server log under the same ref. Exceptions: cancelling a finished job is `409` `KV-C0002`; a build that `POST /plan` sees would fail is `422` with its `KV-B` code; the deadline of `POST /plan` is `504` `KV-I0004`, with its own message. While the event log cannot be written, what starts a job or gives a right is `503` `KV-L0001` (`docs/log.md`); the [interface of a plugin](#the-interface-of-a-plugin) has `502` `KV-X0001` and `501` `KV-X0002`. Clients should key on `code`, not on the message text. Successful responses such as the build log or the install script are unaffected.

### Rate Limiting
The API enforces a sliding-window rate limit per principal and program (default 20 requests per 60 seconds, set by the server variable `KOVAL_RATE_LIMIT`): each client of the identity provider through which a person signs in has room of its own, so one program that sends too much does not stop the others. Every authenticated request counts, with one exception: `GET /build/{id}/status` (and `/admin/build/{id}/status`) polls are counted in a separate bucket with six times the limit (default 120 per 60 seconds), so waiting for a job does not use up the budget for other requests.
- **An install pass** has a budget of its own, of the same size: its requests do not count as its maker's, who can always withdraw it.
- **Exceeding the limit**: the server returns `429 Too Many Requests` (`KV-R0001`) with a `Retry-After` header (seconds).
- `koval job wait` polls every 4 seconds by default and, on a `429`, waits for `Retry-After` and keeps going.
- **Failed sign-ins** with a bearer that is no JWT (that is, guesses at a break-glass token) are also limited per client address: after 20 within 60 seconds, further ones get the same `429` with `Retry-After`. A valid token is not refused because of failures of others at its address. The address is that of the connection (an IPv6 one counts by its /64); forwarded headers are not read, so everybody behind one reverse proxy shares one count of failures.

### Build Caching
To optimize delivery and avoid redundant CPU resource consumption, Koval automatically caches successful build artifacts:
- **When**: the worker consults the cache after it has fetched the requested ref and evaluated `koval.toml`, so the key reflects what would actually be built.
- **Cache Key**: SHA-256 of a canonical JSON document of the inputs of the build, including the identity of the running server, the guest image, the **resolved commit SHA**, the effective flags and the normalised hardware profile; the full list is in [architecture.md](architecture.md#cache-key-and-optimization-mapping).
- **Sharing**: none. Every user has an own cache; what one user built is never served to another, and the same program is built once per user. A user is the principal of the request: an identity of the provider (`sub`; all its access tokens, and a service account has its own), or one break-glass token. An administrator has an own cache like everybody else; separate administrator access to other users' entries is planned and does not exist yet.
- **After an update of the server** the cache starts from zero: the first build of each project is slower again, and `plan` answers `miss` until then. A restart without an update keeps the cache. See [architecture.md](architecture.md#cache-key-and-optimization-mapping).
- **Cache Hit**: every request creates a new job owned by the caller. On a hit the worker copies the cached archive under the new job id and marks the job `done` without compiling.
- **Not cached**: PGO instrumentation builds (`pgo_instrument`) are never stored in or served from the cache.
- **Cache Fallback**: if the cached archive is missing on disk, the job is built normally and its artifact replaces the cache entry.

---


## Endpoint Directory

### 0. Discovery and Identity

#### `GET /auth/config` (public)

Public facts a client needs to find the identity provider; no secrets.

```json
{ "schema": 1, "mode": "oidc", "issuer": "https://idp.example/realms/koval", "audience": "koval-api", "cli_client_id": "koval-cli" }
```

- `mode` is always `oidc` and `issuer` is never `null` (fields kept for older clients).
- **token**: only there, and then `"id"`, when the server takes the provider's ID token instead of its access token (Google). `audience` is then the client id of the CLI, because an ID token is made for one program.
- The CLI uses it when no issuer is configured (see [cli.md](cli.md#7-authentication-token-sources-and-keycloak-login) and [auth-keycloak.md](auth-keycloak.md#issuer-discovery)).

#### `GET /whoami`

Returns the identity of the calling token.

```json
{ "name": "oidc:alice", "is_admin": false, "sub": "00000000-0000-0000-0000-000000000000", "kind": "person", "rights": { "self.read": "own", "job.read": "own", "job.create": "own" } }
```

- **name**: the token name; for a principal of the identity provider `oidc:` plus the preferred user name.
- **is_admin**: whether the caller has administrator rights.
- **sub**: the person's number at the identity provider (`sub`, or what the role file names), or `legacy:<id>` for break-glass.
- **kind**: `person`, `service` or `break_glass`.
- **rights**: every action this request may do, with its scope: `own` (one's own things), `all` (everybody's) or `global`. Shortened above.
- **plugin_rights**: the actions of enabled plugins that this request may use, such as `doctor.report.read`.
- **200 OK**: token valid. **401**: missing, invalid or revoked token.

The panel uses this only to decide what to display. Every admin operation is authorised again by the server.

---

### 1. Trigger Hardware-Aware Build
`POST /build`

Triggers a new background compilation job using a target hardware profile supplied in the request body.

#### Request Headers
- `Authorization: Bearer <token>` (Required)
- `Content-Type: application/json` (Required)

#### Request Body Schema (JSON)
- **hardware** (Object, Required): The hardware profile of the target device (the probe output; the format is specified in [hardware-profile.md](hardware-profile.md)). `cpu`, `memory`, `storage` and `gpu` are required; a missing required field is rejected with **422**.
  - **cpu** (Object):
    - **flags** (Array of Strings): Active CPU instruction sets (e.g. `["avx2", "sse4_1"]`, as `/proc/cpuinfo` spells them).
    - **cache_topology** (String): CPU cache sizes (e.g. `"L1d:32K, L1i:32K, L2:512K, L3:16M"`).
    - **core_count** (Integer): Number of logical cores.
    - **cache_line_size** (Integer or Null): Cache line size in bytes (e.g. `64`).
    - **kernel_version** (String or Null): Host OS kernel release.
    - **cpu_base_freq_mhz** (Integer or Null): Nominal base CPU frequency in MHz.
    - **cpu_max_freq_mhz** (Integer or Null): Peak turbo CPU frequency in MHz.
    - **caches** (Array of Objects, Optional): structured caches of the CPU the probe measures on, see [hardware-profile.md](hardware-profile.md#611-cache-objects-caches).
  - **memory** (Object):
    - **total_bytes** (Integer): Total physical RAM on the device in bytes.
    - **available_bytes** (Integer): Free physical RAM on the device in bytes.
    - **bandwidth_mbs** (Float): Measured memory copy bandwidth in MiB/s.
    - **latency_ns_l1** (Float or Null): Measured L1 data cache access latency in nanoseconds.
    - **latency_ns_l2** (Float or Null): Measured L2 cache access latency in nanoseconds.
    - **latency_ns_l3** (Float or Null): Measured L3 cache access latency in nanoseconds.
    - **latency_ns_ram** (Float or Null): Measured main memory random-access latency in nanoseconds.
  - **storage** (Object):
    - **io_uring** (Boolean): Whether the target kernel supports `io_uring`.
    - **o_direct** (Boolean): Whether the target file system supports aligned `O_DIRECT`.
    - **read_speed_mbs** (Float): Measured read throughput in MiB/s.
    - **write_speed_mbs** (Float): Measured write throughput in MiB/s.
  - **gpu** (Object):
    - **devices** (Array of Objects): Enumerated Vulkan GPU profiles (may be empty). Only `name` is required; a missing field counts as unknown (0, empty or false):
      - **name** (String): Graphics card model name.
      - **vendor_id** (Integer): PCI vendor ID.
      - **device_id** (Integer): PCI device ID.
      - **driver_name** (String or Null): Vulkan driver identifier (e.g. `"radv"`, `"NVIDIA"`).
      - **api_version** (String): Supported Vulkan API version (e.g. `"1.3.275"`).
      - **vram_bytes** (Integer): Device-local memory capacity in bytes.
      - **subgroup_size** (Integer): Native SIMD subgroup width (e.g. `32` or `64`).
      - **has_shader_int64** (Boolean): 64-bit integer arithmetic support in shaders.
      - **has_buffer_int64_atomics** (Boolean): 64-bit SSBO atomic operations support.
      - **has_shared_int64_atomics** (Boolean): 64-bit LDS/shared atomic operations support.
      - **pcie_info** (String or Null): PCIe generation and link width.
      - Also: `device_type` (String), `driver_info` (String or Null), `visible_vram_bytes`, `max_compute_shared_memory_bytes`, `max_workgroup_invocations`, `max_workgroup_size` (3 integers), `supported_subgroup_operations` (Array of Strings), `has_vulkan_memory_model`, `has_timeline_semaphores`, `has_buffer_device_address`, `max_storage_buffer_range`.
  - **numa** (Object, Optional):
    - **node_count** (Integer): Number of NUMA memory nodes.
    - **nodes** (Array of Objects): NUMA node details (`id`, `cpu_list`, `memory_mb`, `distances`).
  - **browser** (Object or Null, Optional): browser capabilities. `koval-probe` writes `null`.
  - **probe** (Object, Optional): what `koval-probe` says about its own run, see [hardware-profile.md](hardware-profile.md). Never part of the cache key.
- **project** (String, Required): `https://` Git URL of the project to build, Rust or C/C++ (e.g. `"https://github.com/example/project.git"`). Other URLs and local paths are refused. What the address may be: [Source addresses](#source-addresses).
- **git_ref** (String, Required): Branch, tag, or exact commit hash to check out (e.g. `"main"`), or `"HEAD"` for the project's default branch. It is resolved to a commit before anything else, and the build cache is keyed by the commit.
- **package** (String, Optional): Rust only; C/C++ projects ignore it. The package to build, by its `name` (`cargo build -p`): normally the root package or a member of the workspace. Its programs are returned. A name that the project's `Cargo.lock` does not have fails the build (`KV-B0001`, also in `POST /plan`); without a readable lock cargo refuses it at build time instead. For the `features` of `koval.toml` see [koval-toml.md](koval-toml.md#cargotoml-feature-declarations).
- **binary** (String, Optional): The name of one program to build (e.g. `"server"`). With `package`, that program of that package. Without `package`, cargo looks for it where `cargo build` at the root would: in a workspace with a root package that is the root package only (unless `default-members` says otherwise), so name the package too for a member's program. If both fields are omitted or `null`, a workspace without a root package is built as a whole, and otherwise what `cargo build` builds at the root.
- **target** (String, Optional): The cross-compilation target triple. Supported triples are:
  - `x86_64-unknown-linux-gnu` (what a build without `target` is for, named; it counts as another request in the cache)
  - `aarch64-unknown-linux-gnu`
  - `armv7-unknown-linux-gnueabihf`
  - `x86_64-unknown-linux-musl`
  - `i686-unknown-linux-musl` (Rust projects; a Rust project asked for `i686-unknown-linux-gnu` is built for it too)
  - `i686-unknown-linux-gnu` (C/C++ projects; chosen without `target` when the profile is of a 32-bit x86 CPU, see [koval-toml.md](koval-toml.md#32-bit-x86-i686-unknown-linux-gnu))
  - `arm-unknown-linux-gnueabihf` (ARMv6, Raspberry Pi 1 and Zero class)
  - `wasm32-unknown-unknown` (Rust projects)
  If omitted or `null`, Koval compiles natively for the host architecture.
- **cmake_args** (Array of Strings, Optional): Extra CMake cache definitions for C/C++ projects built with CMake, for upstream projects that have no `koval.toml` (e.g. `["-DBUILD_SHARED_LIBS=OFF", "-DLLAMA_OPENSSL=OFF"]`). They come after the `[c] cmake_args` of `koval.toml`. Each entry must be `-DNAME[:TYPE]=VALUE` (`TYPE` is `BOOL`, `STRING`, `PATH` or `FILEPATH`; the value may only contain `A-Z a-z 0-9 . _ + , / : = @ -`), at most 256 bytes, at most 64 entries, no `CMAKE_*` variables and no variable defined twice (also not twice across the request and `koval.toml`). An invalid list is rejected with **400**. A request that carries arguments for a project that is not built with CMake (Rust, autotools, Makefile) is accepted, then the job fails with an error before the build starts. See `docs/koval-toml.md`.
- **configure_args**, **make_args** (Arrays of Strings, Optional): arguments of `./configure`, and variables and goals of `make`, for C/C++ projects built that way. Limits, allowed forms and precedence over `koval.toml`: [koval-toml.md](koval-toml.md#configure-and-make-arguments-c-configure_args-c-make_args). An invalid entry is rejected with **400**; a list for the wrong build system fails the job before the build starts.
- **meson_args** (Array of Strings, Optional): options of Meson, `-Dname=value`, for projects built with it: [koval-toml.md](koval-toml.md#meson-options-c-meson_args). Checked and refused like `make_args`.
- **blocks** (Array of Strings, Optional): names of blocks, tools that the build image does not have, besides those of `koval.toml`: [koval-toml.md](koval-toml.md#tools-that-the-build-image-does-not-have-image-blocks). A word that is no name is rejected with **400**; a block that the server does not have fails the job before the build starts.
- **source_dir** (String, Optional): the directory of a C/C++ project inside the repository, such as `"source"`, instead of the one in `koval.toml` (default: the root). A plain relative path without links: [koval-toml.md](koval-toml.md#a-project-in-a-directory-c-source_dir). A malformed path is rejected with **400**; a directory that is not there, or without a C/C++ project, fails the job before the build starts.
- **binaries** (Array of Strings, Optional): the programs to return, instead of the single `binary` (not both). Names use `A-Z a-z 0-9 _ . + -`, at most 64 characters and 64 names. C/C++ projects are built as a whole and these programs returned, with the shared libraries they load; Rust projects build these `--bin` targets (of `package` if given, else of the workspace).
- **submodules** (Boolean, Optional): fetch git submodules or not, whatever `koval.toml` says.
- **swarog** (Object, Optional): `enable` (`true` or `"auto"`) and `allow` (opt-ins), over the `[swarog]` table of `koval.toml`. A request cannot turn the check off.
- **recipe** (String, Optional): the text of a recipe, a `koval.toml` of the person who builds, at most 65536 bytes. Its tables stand for the project's. `source_dir` and `submodules` of the request win over it; the lists of arguments are added after its own, and a name given in both is refused. It cannot weaken the check of the result: [koval-toml.md](koval-toml.md#recipes-a-kovaltoml-from-the-person-who-builds). An invalid recipe is rejected with **400**.
- **pgo_phase** (String, Optional): `"instrument"` builds an instrumented binary. Any other value is rejected with **400**. The optimization build is not requested here: it is created by uploading profiles (see section 9). If omitted or `null`, a standard build is performed.

#### Source addresses

The same rules hold for the project, for each of its submodules and for every source of `[[fetch]]` ([koval-toml.md](koval-toml.md#sources-the-build-would-download-fetch)), in `POST /build`, `POST /plan`, `POST /forge/install` and `GET /install/{project}`:

- **No user name or password** in the address. It is refused with **400** (`KV-U0004`) and not stored.
- **The host is written plainly**: a name or an IP address, optionally with a port. A name with non-ASCII letters is written in its `xn--` form.
- **Plain ASCII, no query and no fragment.** Other characters are written as `%XX`. The address is stored, shown and signed, and a query may hold a secret.
- **A public address.** Loopback, private, link-local, CGNAT, documentation and other non-public addresses are refused: with **400** when the request names the address itself; when a name resolves to one, the job fails and `POST /plan` answers **400**. The server's administrator can name exceptions in `KOVAL_SOURCE_ALLOW_HOSTS` (hosts exactly as written in the address, separated by commas, without ports, e.g. `git.home.lan,10.0.0.5`); they still need `https`.
- **No redirects.** `git` follows none, so give the address the repository really has (often the one ending in `.git`; a GitLab address without it, or the old address of a renamed repository, is redirected). The job, or `POST /plan` with **422**, says that the server answers with a redirect; where it points is not shown.

The server resolves the name, checks every address and tells `git` to use those, which needs **git 2.37 or newer** on the server. With an older git, or one whose version cannot be read, a fetch by name is refused (the job says so; `POST /plan` answers **500** and the reason is in the server log), and the server warns at start. After updating git, restart the server. When the server's environment has `HTTPS_PROXY`, the proxy resolves the name again, so what it may reach is the proxy's own rule; the server must still be able to resolve the name itself.

`git` on the server uses no configuration of the system or of the service account: no filters, hooks, credential helpers or `.netrc`, and no proxy or certificate set in a `gitconfig` (`HTTPS_PROXY` and `GIT_SSL_CAINFO` in the server's environment do count). Files kept in **Git LFS** are not fetched; the build sees their pointer files.

#### Response Schema
- **202 Accepted**: The job is successfully authenticated, saved to SQLite, and pushed into the build queue.
  - Body: JSON containing a unique job identifier.
    ```json
    {
      "id": "00000000-0000-0000-0000-000000000000"
    }
    ```
    With a `recipe` the body also has `"recipe": {"sha384": "<96 hex digits>"}`, the digest of its text. A server that does not know recipes answers without it, and builds without the recipe.
- **400 Bad Request**: Invalid `target`, `binary`, `package`, `pgo_phase`, `cmake_args`, other option or `recipe`. `binary` and `package` must be 1 to 64 characters of `A-Z a-z 0-9 - _` and must not start with `-`.
- **401 Unauthorized**: Missing or invalid authentication token.
- **403 Forbidden**: Keycloak token without the `koval-build` role (`KV-A0003`).
- **422 Unprocessable Entity**: The body is not valid JSON for this schema.
- **429 Too Many Requests**: Rate limit exceeded.
- **503 Service Unavailable**: Bounded memory queue is full (`KOVAL_QUEUE_CAPACITY`, default 10); the job is recorded as failed. Jobs brought back after a restart do not count.

#### Example Command
```bash
curl -X POST http://localhost:8080/build \
  -H "Authorization: Bearer $KOVAL_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{
    "hardware": {
      "cpu": {
        "flags": ["avx2"],
        "cache_topology": "L1:32KB",
        "core_count": 4
      },
      "memory": {
        "total_bytes": 17179869184,
        "available_bytes": 8589934592,
        "bandwidth_mbs": 24000.0
      },
      "storage": {
        "io_uring": true,
        "o_direct": true,
        "read_speed_mbs": 520.0,
        "write_speed_mbs": 480.0
      },
      "gpu": { "devices": [] }
    },
    "project": "https://github.com/example/project.git",
    "git_ref": "main"
  }'
```

---

### 1b. Dry Run of a Build (`POST /plan`)

Says what `POST /build` with the same body would do, without building. It is what `koval plan` calls.

- **Request**: exactly the body of `POST /build` (section 1).
- **Who may call it**: the same as `POST /build`: a legacy token, or a Keycloak token with `koval-build`. It counts against the same rate limit. No job, webhook, cache entry, log or provenance record is written.
- **What it does**: the server applies the same checks to the request, project URL and git ref, fetches the source (and submodules, when `[source] submodules = true`) the same way a job does, and runs the same planning code as the worker. No code of the project runs: no `configure`, `cmake`, `make` or `cargo` command that builds, and no dependency fetch.
- **Warnings** include `the build would fail: ...` when the checkout already shows it and the cache cannot serve the result: the lockfile and manifest rules of the dependency fetch (Rust: every dependency comes from crates.io or from the repository) and flags the guest cannot take (C/C++). Other failures show only in a build.
- **Synchronous**: the answer comes when the fetch is done. Nothing has to be stored or cleaned up later, so there is no plan job. One plan per user and `KOVAL_MAX_CONCURRENT_PLANS` (default 2) in total run at once; the whole plan must finish within `KOVAL_PLAN_TIMEOUT_SECS` (default 120, at most 600). On the deadline, and when the client disconnects, `git` is stopped and the checkout removed. A reverse proxy with a shorter time limit ends the request earlier.

**200 OK**:

```json
{
  "schema": 1, "type": "build_plan",
  "project": "https://github.com/user/project", "git_ref": "main",
  "commit": "<40 hex digits>", "submodules": [],
  "backend": "rust", "build_system": "cargo, all binaries", "job_type": "standard", "target": null,
  "sandbox": "firecracker", "image": {"kernel": "<sha256>", "rootfs": "<sha256>"}, "toolchain": null,
  "source_date_epoch": "1766000000",
  "flags": [
    {"kind": "rustflags", "value": "-C target-feature=+sse3,+avx", "source": "default hardware rules (...)"},
    {"kind": "rustflags", "value": "-C opt-level=3", "source": "koval.toml [[rules]] #1 (cpu_flags=[\"avx\"])"}
  ],
  "settings": [{"table": "rules", "sources": ["koval.toml"]}, {"table": "c", "sources": ["request", "recipe"]}, ...],
  "recipe": {"sha384": "<96 hex digits>"},
  "cache_defines": false,
  "swarog": {"mode": "auto", "applied": "unknown", "reason": "...", "isa_scan": "after_build",
             "target_features": ["avx", "sse3"], "allow": [], "plugin": "<version> (<commit>, LLVM <n>)"},
  "link_rules": [], "time_travel": null,
  "cache": {"status": "miss", "key": "<64 hex digits>", "reason": "your cache holds no artifact for this key"},
  "warnings": [],
  "guard": {"policy": "warn", "verdict": "none_known", "refused": false}
}
```

- `guard`: the verdict of [KOVAL Guard](#guard), shortened here. With `refused: true` a build would end there; the plan is still a `200`.
- `flags[].kind`: `rustflags`, `cflags`, `cxxflags`, `ldflags`, `feature`, `env`, `cmake_arg`, `configure_arg`, `make_arg`, `meson_arg`, `source_dir`, `binary` (one of `binaries`) and `request` (`submodules` or `swarog` of the request). `source` is text for people. Host paths of PGO instrumentation are not shown.
- `settings`: every table of `koval.toml` with those who had a say in it, the first one wins: `request`, `recipe`, `koval.toml`, or only `default`. In `swarog` a later one cannot weaken the check, so that entry also has `keys`: `key`, `value` and the `source` that decided it. `recipe`: the SHA-384 of the request's recipe, `null` without one.
- `blocks`: the blocks of this build, each with `name`, `sha256` of its file and `source`, who asked for it (`meson.build`, `koval.toml [image] blocks`, `recipe [image] blocks` or `build request (blocks)`); absent without one.
- `plugins`: the plugins that take part, each with `id`, `version` and `digest` (`sha384:...` of its manifest); absent without one. The root image is then the plugin's, and `image.rootfs` is empty.
- `toolchain` (`rustc -vV`, `cargo -vV`) replaces `image` on a server without a VM sandbox.
- What only a build can tell is never guessed: `swarog.applied` is `yes`, `no` or `unknown` (`enable = "auto"` with a usable plugin: it depends on the ISA scan of the plain build), and the ISA scan result itself is not part of the plan.
- `cache.status`: `hit`, `miss`, `not_cacheable` (PGO instrumentation) or `unknown` (a server without a VM, and a checkout with a `rust-toolchain` or `.cargo/config` file: the plan does not run the toolchain such a file selects, so there is no key). `hit` means your cache holds an artifact for the key; the job verifies its digest before serving it.
- **Cache visibility** is that of builds: the answer is about your own cache only ([Build Caching](#build-caching)). Whether another user built the same changes nothing in it. The key itself does not depend on who asks. The plan looks the key up only after your own request fetched the source, and returns no job id, time or digest of the stored entry.

**Errors**:

| Status | `code` | When |
|---|---|---|
| 400 | `KV-U0004` | Invalid request field, project URL (see [Source addresses](#source-addresses)) or git ref. |
| 401, 403 | `KV-A0002`, `KV-A0003` | As for `POST /build`. |
| 422 | `KV-U0004` | The body is not valid JSON for this schema. |
| 422 | `KV-B0001`, or the `KV-B` code of the cause | The build would fail: fetch failed, unsupported project, unreadable or invalid `koval.toml`, and so on. `message` is what the job's `error_msg` would say. |
| 429 | `KV-R0001` | Rate limit, or too many plans running; with `Retry-After`. |
| 500 | `KV-I0001` | Server problem (generic message with a reference id). |
| 504 | `KV-I0004` | The deadline passed. This 5xx keeps its message. |

---

### 2. Query Build Job Status
`GET /build/{id}/status`

Retrieves the current execution state, timing, and compilation outcome for a specific build job.

#### Request Headers
- `Authorization: Bearer <token>` (Required)

#### Path Parameters
- **id** (String, Required): The unique UUID returned by the build initiation endpoint (e.g. `00000000-0000-0000-0000-000000000000`).

#### Response Schema
- **200 OK**: Job found. Returns status details.
  - **status** (String): Current state (one of `"queued"`, `"building"`, `"done"`, `"failed"`, `"cancelled"`). `done`, `failed` and `cancelled` are final.
  - **queued_at** (String): ISO 8601 timestamp representing job creation time.
  - **started_at** (String or Null): ISO 8601 timestamp representing when compilation began.
  - **finished_at** (String or Null): ISO 8601 timestamp representing job completion time.
  - **error_msg** (String or Null): Compilation errors or runtime failure diagnostic details. It starts with `KV-I0001:` when the server, not the project, is the reason: the server restarted while the build was running, or could not bring a waiting job back. Start such a job again (for a PGO optimization: upload the profiles again). Waiting jobs otherwise survive a restart ([architecture.md](architecture.md#what-a-restart-does)).
    When the project's own build failed, the first line ends with the first error of its log, if that is in a form that KOVAL knows (compilers, linkers, make, ninja, CMake, Meson, `configure`, cargo): `. The build's own words: "..."`, one line, at most 200 characters and then `...`, without control characters. When CMake, pkg-config, Meson or the pkg-config test of `configure` stopped the build because a package was not found, the second line names it (at most four names) and says that the build image does not have it. Both are for people and have no fields of their own: they come from the log, which is the project's text, and a program should not decide by them. What follows is the log, cut in the middle.
  - **error_text** (Object, when the server has the message in Polish too): `{"en": "...", "pl": "..."}`, for a person. `en` is `error_msg` without the paragraph of suggestions at its end. Logs, compiler output, names and the words of a plugin in it are the same in both. Absent: show `error_msg`; jobs of older servers, and messages that nobody has translated, have only that.
  - **position** (Integer or Null): Queue position index if state is `"queued"` (1-indexed).
  - **job_type** (String): Type of compilation job (e.g. `"standard"`, `"pgo_instrument"`, `"pgo_optimize"`).
  - **recipe** (Object, only for a job asked with a recipe): `{"sha384": "<96 hex digits>"}`.
  - **artifact_sha256** (String, only when status is `"done"`): The SHA-256 hash of the generated binary artifact; the field is absent otherwise.
  - **guard** (Object, when the job got as far): the verdict of [KOVAL Guard](#guard) of the time of the job, also for a refused one. **guard_now** (Object, only when it is another one today): `{"compared_at", "report"}`.
  - **build_metadata** (Object, for `"done"` jobs that have metadata, and for `"failed"` jobs that have `suggestions`): `{"schema": 1, "swarog": {...}}` for C/C++ and Rust builds on x86. When nothing was checked against the target CPU, the document has `isa_scan: {"status": "not_run", "reason": "..."}` (for any target; `swarog` is then absent, or its `scan` holds no instructions). `isa_scan: {"status": "incomplete", "reason": "..."}` means that something was scanned but not everything: see `scan[].undecodable_reached` and `unread`. No `isa_scan` member means that x86 code was scanned, no path was found into code that cannot be decoded, and every file that was not read is a header, text or data; artifacts cached by an older server may lack it too. Fields of `swarog`:
    - `policy`: the `[swarog]` table in effect.
    - `applied`: whether the artifact was built with SWARog.
    - `decision`: why, in words.
    - `rebuild_failed` (only when present): the rebuild of `enable = "auto"` did not happen because that build never reported how it ended (time limit, the VM did not start, a server error); the text says which. `decision` or `error_msg` then says so too, and a `done` result is not cached: the same request builds again.
    - `plugin`: version, commit, LLVM version and sha256, from the build image.
    - `target_cpu` and `target_features`.
    - `package`: the plugin whose SWARog the returned build was made with (`id`, `version`, `digest`); absent: that of the build image, or none. `plugin` says who SWARog is in both cases.
    - `scanned_by`: the scanner plugin that read the files (`id`, `version`, `digest`), when one did; absent: the server's own scan ([plugins.md](plugins.md#a-plugin-in-a-build)).
    - `scan`: the ISA scan of each returned binary. Each entry gives the instruction count and how many instructions are outside the target, grouped by mnemonic, with the first offending instructions and their functions. `undecodable` counts places in code sections that are no instruction (mostly tables); `undecodable_reached` those that control flow reaches, so what they need is not checked, with the first addresses in `undecodable_reached_at` (absent when there are none). `walk_cut: true` (absent otherwise) means that the file has too many branches to follow them all (more than 1048576 waiting at once); it counts as not fully checked too. Such a file fails the job under `on_violation = "error"`; otherwise it is named in `warnings`. No path is walked in object files and static libraries, which are not linked: their places are only counted.
    - `scan_without_swarog`: the scan of the plain build when it was rebuilt.
    - `guest_report`: the intrinsics the pass reports as lowered or kept native, with counts. These are claims from the build VM; the scan is the check. `cut` is there and true when the reports name more values than are kept, `not_read` says why they could not be read at all. `assembly` (only when there was something) is about assembly files of C and C++ projects and of Rust crates: `files_rewritten`, `replaced` and `refused` (numbers of instructions the target lacks), `sites` (each place: `file`, `line`, `instruction`, `action` = `replaced` with the `rule` and the `test` that compares it with the real instruction, or `refused` with a `reason`, and `count`; at most 2000) and `files_not_read` (`file`, `reason`). A `tzcnt` left there and a file that was not read are also in `warnings`, because the scan cannot tell a hand-written `tzcnt` from `rep bsf`. `inline_assembly` (only when the pass met a block of inline assembly) has `kept` (blocks in which nothing was found that the target lacks), `replaced` (blocks), `refused` (instructions the target lacks that stay) and `sites`: `file`, `line` (0: the program has no debug information), `function` (empty for assembly outside functions), `text` (the first 200 bytes), `instruction`, `action`, `count`, and either `rule`, `test` and `constant_time` or a `reason`; at most 2000. A place that could not be read (raw bytes, a name made by a macro) has a `reason` that starts with `not read: ` and is also in `warnings`.
    - `guarded`: instructions of the scan accepted because they are proven to run only after a CPUID test, per file: `file`, `instructions`, `by_needs` (count per missing feature set) and `tests` (features the tests prove).
    - `unproven`: the rest, per file: `file`, `unguarded` and `unknown` (counts per feature set) and `reasons` (count per reason code, see `swarog-doctor.md`; the server adds `no_guard`: the file has no CPU feature test, `unknown_evidence`: guarded only on evidence the server does not accept, `no_proof`: no proof was made). `scan` keeps counting every instruction outside the target.
    - `exceptions`: findings accepted by `[[swarog.exception]]` (deprecated; file, pattern, features, instructions, `reason`, `until`); each also appears in `warnings`.
    - `unread`: the returned files that the scan did not read: `total`, `notable` (those that can be run or unpacked), `by_kind` (count per kind) and `files` (`file`, `kind`, `reason`; the notable ones first, at most 100; control and invisible characters are removed from names, which are cut at 200 characters). Notable kinds: `script` (starts with `#!`), `executable` (a file at the top with the execute bit), `other_elf` (ELF for a machine other than x86), `other_program` (PE, Mach-O, WebAssembly), `archive` (archives and compressed files, but not compressed manual pages under `share/man` and `share/info`) and `unscanned_x86` (an x86 program or static library the scan could not read). The others are `header` and `other`. With `notable` above 0 there is one warning that names up to five of them, `isa_scan.status` is `incomplete` (or `not_run` when nothing was scanned), and a `decision` that says "clean" ends with "; some returned files were not read". The build does not fail for it. Files that are left out of the result are under `left_out`, not here. Older servers have no `unread`.
    - `warnings`.
    - `hint` (only for a Rust project that is only scanned and has instructions outside the target): whether SWARog can help. `verdict` is `can_help`, `may_help` or `cannot_help`; `reasons` holds codes: `no_swarog_in_image`, `swarog_plugin_stopped` (`plugin_stopped` then says why the plugin `swarog` is not used), `image_unreadable`, `no_replacement`, `unknown_features`, `opt_in`, `precompiled_std`, `outside_rust_code` (not a Rust function: C, assembly or `#[no_mangle]`), `std_32_bit`, `no_symbols`, `not_all_listed`, `not_fully_checked`. `features_without_replacement` and `opt_ins` (keys of `[swarog] allow`) are lists, `koval_toml` is the text to put in `koval.toml` and `build_option` the flags of `koval build`; the last two are `null` when there is nothing to suggest (`build_option` also for PGO jobs, and when `on_violation` is needed, which a request cannot set). `warnings` says the same in English, in the entry that starts with `SWARog hint: `.
  - `build_metadata.suggestions` (C and C++, and of `items` only `submodules` for other languages; only when there is something to say): options that may make the build pass, worked out from the project's own files, the missed CPU features, the hardware profile and the log. `proven` is always `false`: only a build with them shows whether they work, and KOVAL never applies them itself; they are not part of the signed provenance. Members: `project`, `git_ref`, `items` (each with `field`: `cmake_args`, `configure_args`, `make_args`, `meson_args`, `source_dir` or `submodules` (its `value` is the text `true`); `value`; `reason`: `feature_switch`, `dispatch_switch`, `cpu_variable`, `wrong_cpu` (takes the place of the request's own value), `configuration_name`, `build_file_below_root`, `library_not_returned`, `assembly_switch` (the refused code comes from assembly that SWARog cannot change) or `submodules_not_fetched` (the build failed, and directories of the project's own git submodules were empty); and, when known, `file` and `line` of the checkout), `request` (the members of the next `POST /build` besides `hardware`, `project` and `git_ref`: the job's own options and the suggested ones), `refused` (at most 8 of the places the first scan refused: `file`, `function`, `needs`) and `incomplete` (the project was not searched in full). Every value has passed the checks of a request; none turns the ISA check off or adds a SWARog opt-in. A failed job's `error_msg` ends with the same in English, from a line starting with `Koval suggests`. A `done` result whose program needs a library that is not in it says so in `build_metadata.notes`, a list of `{"kind": "library_not_returned", "file", "library"}` and `{"kind": "cpu_of_build_machine"}` (the project chooses its code by processor name, and that name came from the build machine or does not fit the target); `swarog.warnings` (`build_metadata.warnings` when there is no `swarog`) has the same in English, in the entries that start with `Result note: `. When a first build is refused and Koval builds again with SWARog, the suggestions are in the job's log before that second build starts. `tables` holds the same as whole tables of a [recipe](koval-toml.md#recipes-a-kovaltoml-from-the-person-who-builds) (`c`, and `source` and `swarog` when the request is about them), together with what the project's file or the recipe of the job says there now. For a job with a recipe, `recipe` is its SHA-384 and `request` only adds to it.
  - A 32-bit C/C++ build (`i686-unknown-linux-gnu`) has `build_metadata.c_target`: `target` and, when the files need one, `glibc_required`, `glibcxx_required` and `cxxabi_required` (the highest symbol version any returned file needs). The install script refuses a system with an older glibc.
  - With `[time_travel]` in `koval.toml`, `build_metadata` also has `time_travel`, for Rust builds too: `run`, `on_failure`, `timeout_secs`, `baseline` and `instants` (each run as `{label, at, exit_status, outcome, signal}`, with `outcome` one of `pass`, `fail`, `timeout`, `signal`; `at` is null for the baseline), `verdict` (`pass`, `clock_dependent_failure`, `baseline_failed` or `not_runnable_here`) and `warnings`. A job that fails the test has no metadata; `error_msg` starts with `KV-B0007` or `KV-B0008` and lists the runs. The statuses are claims from the build VM.
  - With `[swarog_ext] link` rules (C/C++), `build_metadata` also has `swarog_ext.link`: `policy` (`link`, `on_unredirected`), `rules` (per rule `id`, `action`, `symbols`, `files` (`path`, `sha256`), `cflags`, `ldflags`, `oracle` (per symbol `symbol`, `driver`, `compare`, `cases`, `cases_sha256`, `verdict`), `binaries` (per returned program `file`, `stripped`, `symbols` with `redirected`/`original` counts and sites `{address, function, via}`, `imported`, `defined`, `wrapper_defined` and, for a replaced symbol, `replacement_code` (`same_as_driver`, `not_named`, `not_compared`); `problems` when the file could not be read in full; and `libraries` that call a symbol themselves), `sites`, `sites_not_redirected`), `basis` (who says it: `oracle`, `libraries`, `replacement_code`, `call_sites`), `not_examined` (`file`, `reason`; at most 100) with `not_examined_total`, and `warnings`. A job whose oracle fails has no metadata; `error_msg` starts with `KV-B0009`, or `KV-B0010` for calls that were not redirected. Oracle output, the driver the replacement is compared with and library uses are claims from the build VM; the sites come from the server's disassembly. See `koval-toml.md`.
  - With `[[fetch]]`, `build_metadata` also has `source.fetch`: a list of `{name, url, digest, subdir}`, where `digest` is `sha256:`, `sha384:` or `sha512:` with the digest of the archive, or `gitCommit:` with the commit (`subdir` only when given). `POST /plan` answers the same list as `fetch`, without fetching.
  - `build_metadata.texts`: the sentences of this document that the server has in Polish too, a list of `{"en": "...", "pl": "..."}`, each once, at most 128 KiB. To show `isa_scan.reason`, `swarog.decision`, a warning, `rebuild_failed`, or the `reason` of a place, a file or a library, look for the entry whose `en` is the same text. Without one the English is all there is: an older server, or words of the project, the build or a plugin, which are never translated. What the build says of itself (`guest_report`) stays its claim also when a sentence of SWARog is found here: say that the build says it, and put it in quotation marks, translated or not, because any words can stand in place of a name in it. `texts` is for people only, is not part of the signed provenance, and is not in the archive.
  - After a failed CMake build `suggestions.downloads` may list sources that the build wanted to download: `name`, `url`, `git`, `digest`, `git_ref`, `file`, `line`, `patched` and `problem` (`no_digest`, `no_commit`, `address`, `zip`, `no_extract`, `external_project`; absent when the entry is complete). The complete ones are in `suggestions.tables.fetch`. `suggestions.without_submodules`: names of `[[fetch]]` sources whose git submodules were not fetched.
  - When the project opted into submodules, `build_metadata` also has `source.submodules`: a list of `{path, url, commit, level}`; the document then exists for Rust builds too.

    See `plugins/swarog/docs/koval-integration.md`. A job served from the cache carries the metadata of the original build.
  ```json
  {
    "status": "done",
    "job_type": "standard",
    "queued_at": "2026-05-17T17:29:45Z",
    "started_at": "2026-05-17T17:29:48Z",
    "finished_at": "2026-05-17T17:30:00Z",
    "error_msg": null,
    "position": null,
    "artifact_sha256": "4b16c3735895bf1b995215fea38359f797ca1bb89d09bc3536eb54f26549392e"
  }
  ```
- **401 Unauthorized**: Missing or invalid authentication token.
- **404 Not Found**: No such job, or it is somebody else's: the same answer, also for an administrator (see [Things of others](#things-of-others-admin)).

#### Example Command
```bash
curl -X GET http://localhost:8080/build/00000000-0000-0000-0000-000000000000/status \
  -H "Authorization: Bearer $KOVAL_TOKEN"
```

---

### 3. Download Optimized Target Binary
`GET /build/{id}/binary`

Downloads the final, hardware-optimized binary packaged as a `.tar.gz` archive.

#### Request Headers
- `Authorization: Bearer <token>` (Required)

#### Path Parameters
- **id** (String, Required): The unique UUID of a successfully completed job (e.g. `00000000-0000-0000-0000-000000000000`).

#### Response Schema
- **200 OK**: Binary archive exists and is downloaded as a `.tar.gz` byte payload.
  - **Headers**:
    - `Content-Type: application/octet-stream`
    - `Content-Disposition: attachment; filename="00000000-0000-0000-0000-000000000000.tar.gz"`
    - `x-sha256: e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` (SHA-256 integrity checksum).
- **401 Unauthorized**: Missing or invalid authentication token.
- **404 Not Found**: No artifact for this job: the job does not exist, is somebody else's (an administrator uses `/admin/build/{id}/binary`), is not finished, failed, or the archive is missing from storage.

#### What is in the archive

One `tar.gz`. **Programs are at the top**, as before; a project that installs
only programs gets exactly that. A C/C++ project that installs libraries also
gets them, under the paths they have below the install prefix `/usr`:

```
prog                          programs (from bin/)
include/...                   headers
lib/libfoo.so  -> libfoo.so.1 -> libfoo.so.1.2    shared libraries with their links
lib/libfoo.a                  static libraries
lib/pkgconfig/foo.pc          pkg-config files (also share/pkgconfig/)
lib/cmake/...                 CMake package files (lib64/ likewise)
```

- Other files a project installs (manual pages, data, plugins with other
  names, links in `bin/`) are not returned.
- With `binary` set, the archive holds that program and only the shared
  libraries of the build that it loads (and the ones those load): no headers,
  no static libraries.
- pkg-config files name `/usr` paths, as installed. Unpacked somewhere else,
  rewrite them (the install script does). `pkg-config --define-prefix` helps
  only for files that write their directories as `${prefix}/...`; some (for
  example OpenBLAS's) name `/usr/lib` directly.
- CMake builds install libraries into `lib/`, and their programs and libraries
  get a run path that starts with `$ORIGIN/lib:$ORIGIN/../lib`, so they find
  their libraries both in an unpacked archive and under a prefix. A run path
  the project sets itself (`INSTALL_RPATH`) stays, after these two. A project
  that replaces CMake's linker flags (`CMAKE_EXE_LINKER_FLAGS`) and sets its own
  run path, and Makefile and autotools programs, may need `LD_LIBRARY_PATH`.
- Symbolic links are only the library and header links described above, each to
  a name in its own directory. The server checks every one; the build cannot
  send links itself.
- A static library that fails the check is left out of the archive and named in
  the job's warnings (`koval-toml.md`); a program or shared library that fails it
  fails the job.
- Every ELF file and every member of a static library is checked against the
  target CPU (see `[swarog]` in `koval-toml.md`). A CPUID guard can be proven
  in programs and shared libraries, not in static libraries.

The signed provenance covers the digest of the whole archive.

#### Verification Protocol
When integrating with this endpoint, your deployment script must calculate the SHA-256 checksum of the downloaded file and compare it against the value returned in the `x-sha256` header to ensure absolute file integrity before extracting:

```bash
# 1. Download packaged binary archive to /tmp/output.tar.gz
curl -X GET http://localhost:8080/build/00000000-0000-0000-0000-000000000000/binary \
  -H "Authorization: Bearer $KOVAL_TOKEN" \
  -o /tmp/output.tar.gz

# 2. Check sha256 checksum on Linux
sha256sum /tmp/output.tar.gz
```

The `x-sha256` header only detects transfer errors. To check that the server
built the file, verify its signed provenance (section 3c): `koval verify`.

---

### 3b. Build Log
`GET /build/{id}/log`

Returns the build log of a sandboxed job as `text/plain` (at most the last 8 MiB). A log of one build that is longer than 4 MiB is cut in the middle: its first 1 MiB and its last part stay, with a line saying how many bytes were cut. Same access rule as status and binary: the owner, otherwise **404**; for others `/admin/build/{id}/log`. A job's error message (`error_msg`) holds only the first 20 and the last 80 lines; this endpoint has everything. **404** also when no log exists.

```bash
curl http://localhost:8080/build/00000000-0000-0000-0000-000000000000/log \
  -H "Authorization: Bearer $KOVAL_TOKEN"
```

When a project is built twice (`[swarog] enable = "auto"` and the first build
had instructions outside the target), the log holds both builds in order,
each after a header line; a log of one build has no header:

```text
[koval: build 1 of 2, without SWARog]
...
[koval: build 2 of 2, rebuilt with SWARog because the first one had instructions outside the target]
...
```

The 8 MiB limit then holds for both together: the second build keeps its end
first, the first build gets the rest of the room, and a build whose start was
cut says so. Servers before 2026-12-20 kept the second log in a file that no
endpoint returned (`<job>.swarog.log`); the server merges such files into
their job logs when it starts.

A job whose VM did not finish (timeout, cancel) has no log from the output
disk; its log is then what the live view saw (see 3d), with a last line
saying so. A job that a restart of the server ended may have no stored log
(**404**), or only the log of its first build.

---

### 3c. Signed Provenance
`GET /build/{id}/provenance`

Returns the provenance bundle of a finished job (`application/json`, media
type `application/vnd.koval.bundle.v1+json`): the in-toto / SLSA v1 statement
signed with **ML-DSA-87 and SLH-DSA-SHA2-256s**, the inclusion proof of the
statement in the server's transparency log, and the log checkpoint signed with
both algorithms. Format, canonical JSON and the checks a verifier makes:
`provenance.md`. The same file is stored as `<job>.provenance.json` next to
the archive.

- Same access rule as status and binary: the owner, otherwise
  **404**; for others `/admin/build/{id}/provenance`.
- **404** also when the job is not finished, or finished while the server had
  no signing keys (unsigned; see `server admin provenance-keys` in
  `provenance.md`).

```bash
curl http://localhost:8080/build/00000000-0000-0000-0000-000000000000/provenance \
  -H "Authorization: Bearer $KOVAL_TOKEN" -o output.provenance.json
koval verify output.tar.gz --bundle output.provenance.json --keys trusted-keys.json
```

#### `GET /keys` (public)

The server's public signing keys, with their status, without
authentication. Verifiers pin them by key id (`koval verify --keys`).

```json
{
  "keys": [
    { "keyid": "koval:ml-dsa-87:sha384:<hex>", "alg": "ML-DSA-87", "publicKey": "<base64, 2592 bytes>", "status": "active", "created": "2026-12-19T08:00:00+00:00" },
    { "keyid": "koval:slh-dsa-sha2-256s:sha384:<hex>", "alg": "SLH-DSA-SHA2-256s", "publicKey": "<base64, 64 bytes>", "status": "active", "created": "2026-12-19T08:00:00+00:00" }
  ]
}
```

`status` is `active` (signs new statements), `retired` (kept so that older
bundles still verify) or `revoked` (verifiers refuse its signatures;
[provenance.md](provenance.md#key-states)). An empty list means no keys were
generated.

#### `GET /log/checkpoint` (public)

The newest signed checkpoint of the transparency log: a DSSE envelope whose
payload is `{"origin", "treeAlg": "rfc6962-sha512", "treeSize", "rootHash"}`
in canonical JSON, signed with both algorithms. **404** while the log is
empty. It holds only a tree size and a root hash, never build data.

---

### 3d. Live Build Log (Server-Sent Events)
`GET /build/{id}/log/stream`

The build log as it is written, as `text/event-stream`. Scope `koval-read`;
the same access rule as `GET /build/{id}/log` (the owner,
otherwise **404**, the same answer as for a missing job; for others
`/admin/build/{id}/log/stream`).
Opening a stream counts as **one** request against the rate limit, however
long it stays open.

Events. `data` is always one line of JSON:

| Event | `data` | `id` |
|---|---|---|
| `log` | `{"seq": n, "first": f, "lines": ["...", ...]}`: lines `f` to `n` (numbered from 1) | `n` |
| `gap` | `{"from": a, "to": b}`: lines `a` to `b` left the server's buffer before this client read them | `b` |
| `reset` | `{"reason": "second_build"}` or `{"reason": "live_view_incomplete"}`: forget the lines so far; the log follows from line 1 | line 0 |
| `status` | `{"status": "building", "phase": "build"}`, sent at the start and on every change. `phase` (only while building) is one of `fetch`, `prepare`, `build`, `rebuild` (the second build with SWARog), `sign` | none |
| `end` | `{"status": "done"}`: the final status (`done`, `failed`, `cancelled`); the server then closes the stream | none |

A comment line (`: `) is sent at least every 15 s while nothing else is.
`Last-Event-ID` (sent by `EventSource` on reconnect, or by hand) resumes after
that line. Treat the id as opaque: it is the line number `n`, and `2-n` once
the log holds two builds. `seq`, `first`, `from` and `to` are always plain
line numbers.

```text
event: status
data: {"status":"building","phase":"build"}

event: log
id: 3
data: {"seq":3,"first":1,"lines":["   Compiling itoa v1.0.11","   Compiling vmhello v0.1.0 (/run/in/src)","    Finished `release` profile [optimized] target(s) in 1.52s"]}

event: end
data: {"status":"done"}
```

- **Queued job**: `status` events until it starts, then as for a running job.
- **Running job**: the lines come from the build VM's serial console (see
  below), at most 512 lines or about 64 KiB per event.
- **Finished job**: the stored log (`GET /build/{id}/log`) is replayed from
  line 1 (or after `Last-Event-ID`), then `end`.
- **When a running job ends**, the stream goes on with the stored log: from
  the line after the last live one when the live lines were exactly its
  start, otherwise (output was skipped) after a `reset` from line 1. So a
  client that stays connected always ends with the complete log. A client
  that reconnects with `Last-Event-ID` only after the job ended gets no
  `reset`; if a live line said that output was skipped, start from line 1.
- **Restart of the server**: the connection breaks. After a reconnect a job
  that was running is `failed`; a waiting one is followed as before.
- **Access** is checked again every 15 s: revoking the token closes the
  stream without `end`. The expiry time of a Keycloak access token is
  checked only when the stream opens.
- **429** (with `Retry-After`) when the caller already has 4 open streams
  (`KOVAL_LOG_STREAMS_PER_USER`) or the server has 64
  (`KOVAL_LOG_STREAMS_TOTAL`).

**How live it is.** Build output leaves the microVM in two ways. The full log
is written inside the guest and returned on the output disk when the VM has
finished; that is the authoritative log (`GET /build/{id}/log`). For the live
view the guest copies the same log to its serial port every 0.25 s, at most
8 KiB each time (about 32 KiB/s); Firecracker writes the serial port to its
stdout, which the server reads. So:

- lines arrive with 0.25 to 1 s delay while the build prints slowly;
- a build that prints faster than about 32 KiB/s is shown in parts, with a
  line `[koval: N bytes not shown in the live view; ...]` where bytes were
  skipped;
- at most 16 MiB of console output is read per job;
- the fetch and dependency vendoring before the VM starts are not shown;
- the live lines and the stored log can differ (skipped parts, and the
  build itself can write to the serial port). The stored log is the
  reference.
- when the project is built a second time (`[swarog] enable = "auto"`), the
  log gets a header line before each build (see 3b). The numbers change, so
  the stream sends `reset` (`second_build`) and starts again with the first
  build's full log; the second build follows live.

The server keeps the newest 10 000 lines (at most 1 MiB) of each running
job. A client never slows a build: each client only has a position in that
buffer, and one that falls behind gets a `gap` event and continues with the
lines still there.

**Everything in the stream is untrusted output of the build.** The server
cleans each line before it is sent (the text of `GET /build/{id}/log` is
raw): ANSI escape sequences (CSI,
OSC such as window titles and hyperlinks, DCS/SOS/PM/APC strings and other
short `ESC` sequences), 8-bit C1 controls, all other control characters (C0, DEL;
a tab becomes a space, `\r` is dropped) and the Unicode direction overrides
U+202A to U+202E and U+2066 to U+2069 are removed; invalid UTF-8 becomes
U+FFFD; a line is cut at 4096 bytes (`[koval: line cut]` is appended).
Clients must still treat the text as untrusted (escape it in HTML).

```bash
curl -N http://localhost:8080/build/00000000-0000-0000-0000-000000000000/log/stream \
  -H "Authorization: Bearer $KOVAL_TOKEN"
```

---

### 3e. Cancel a Job
`POST /build/{id}/cancel`

Scope `koval-build`. Only the owner; anyone else gets
**404**, as for a missing job. An administrator cancels the jobs of others
with `POST /admin/build/{id}/cancel`. No request body.

| Job status | Answer | What happens |
|---|---|---|
| `queued` | **200** `{"id": "...", "status": "cancelled"}` | The job never starts. |
| `building` | **202** `{"id": "...", "status": "cancelling"}` | The running step is stopped (the VM gets the same stop and cleanup as on a timeout: VM process killed, jail, uid slot and cgroup released); the job ends `cancelled`, usually within a few seconds. With a `koval-jail` older than 2026-12-20 the VM cannot be stopped early: the job ends `cancelled` only when the VM ends by itself or times out. Poll the status or watch the stream for the end. |
| `cancelled` | **200** `{"status": "cancelled"}` | Nothing (idempotent). |
| `done`, `failed` | **409** `KV-C0002` | Nothing. |

A cancelled job has `error_msg` `KV-C0001: cancelled on request` (after a
revocation of its owner, the text in [section C](#c-revoke-a-bearer-token)), no
artifact, no cache entry and no signed provenance; its log stays readable.
A cancel and the end of the build never both win: once the server starts
signing a finished build's provenance (the transparency log is append-only),
a cancel gets **409** `KV-C0002` and the job ends `done`. Webhooks are sent
for `cancelled` like for the other final statuses.

```bash
curl -X POST http://localhost:8080/build/00000000-0000-0000-0000-000000000000/cancel \
  -H "Authorization: Bearer $KOVAL_TOKEN"
```

---

### 3f. The Event Log
What is in it, what each field and event means: [log.md](log.md).

| Address | Right | Gives |
|---|---|---|
| `GET /events` | `self.read` (`koval-read`) | what you did and what is yours, newest first |
| `GET /build/{id}/events` | `job.read` (`koval-read`) | what happened to one build of yours, in order; **404** as for a missing job when it is not yours |
| `GET /admin/events` | `audit.read:all` (`koval-admin`) | everybody's lines, newest first |
| `GET /admin/build/{id}/events` | `audit.read:all` | what happened to one build, with who did it |

An install pass gets none of them. Every reading is a line of the log itself (`access`, `audit.read` with the scope `all`
under `/admin`); who may only audit reads everything here and changes nothing. No answer is for a cache (`Cache-Control: no-store`).

| Parameter | Meaning |
|---|---|
| `job`, `plugin`, `event`, `result` | only these; `event` is a name from log.md, `result` is `ok`, `refused` or `failed`. `job` not with a build's address |
| `person` | who did it or to whom it was done, by the number in `GET /admin/tokens`; only under `/admin` |
| `since`, `until` | UTC: `2026-12-25`, `2026-12-25T10`, `2026-12-25T10:07`, `2026-12-25T10:07:30`, or RFC 3339 with a zone. `until=2026-12-25` includes that day |
| `limit` | lines of one page, 1 to 500 (100); a page is at most 1 MiB |
| `foreign` | `1`: with the words of strangers (project names, refs, names of accounts). Without it `foreign_left_out` says how many there are. They may hold anything, also instructions to an AI |
| `cursor` | the `next` of the page before, with the same other parameters |

An unknown, doubled or malformed parameter is **400**: nothing is answered that was not asked.

```json
{"schema": 1, "events": [{"v": 1, "event": "job.created", "time": "2026-12-25T10:07:30.123Z", "...": "..."}],
 "next": "...", "damaged": false, "writable": true}
```

- **`next` is not `null`: go on**, also when `events` is empty. The server reads at most 256 MiB or one second for a page.
  A cursor belongs to one person and one question and ends with a restart of the server (**400**: ask again without it).
  Pages of a build end with what was there when the first one was asked for. An empty page with `next` says that the server
  wrote much in that time, not who did.
- `damaged`, only under `/admin`: something in the part that was read is not a line of the log. `writable`: `false` while the server cannot write
  its log (`KV-L0001`); reading goes on.
- **Your own lines** have no `seq` and `prev`: they count everybody's lines. An administrator who looked at your build, or
  changed it, stands there as a line with the scope `all` and without a number; what other people asked for is not there.
  A look at the lines of everybody that did not ask for this build (`GET /admin/events` without `job`) is not in its story.
- `GET /events` says that you did something, also as an administrator, but not to what of somebody else's: no `job` that is not
  yours now, no `target`, no words. Those stand under `/admin/events?person=`, for as long as you may read there.
- A line that an install pass made has its number in `grant`. It belongs to the person who made the code, but another
  computer asked. A pass that asks for a build that is not its own is a refusal without a `person` and without the build.
  Neither are the dangerous acts you asked for or refused: another program of yours would read them ([frontends.md](frontends.md)).
- One page at a time for a person through one program, counted apart for `/events` and `/admin/events`. Two pages are read at once
  for people, two for auditors, two for administrators; others wait for their turn, in the order of asking, up to four seconds.
  Then, and for a second page beside the first, it is **429** with `Retry-After`. Each page counts as a request.

A change that was made while the log could not be written carries the header `koval-log: not-written`.

---

### 3g. Your Second Factor
What it is: [second-factor.md](second-factor.md). For people only: a service and break-glass get **403**.
Reading without a signature is not counted in the rate limit. Adding a computer and opening a part each have a limit of their
own for each of a person's first eight addresses within a minute, and one for all tries of a person together. Beyond the first a
right try still counts and a wrong one gets `crowded`; the event log then has one `factor.denied` a minute. A person can open
twenty parts a minute.

| Address | Right | Gives |
|---|---|---|
| `GET /factors` | `self.read` (`koval-read`) | `address` and `identity`: in every proof this server is named `address#identity`; `person`: `issuer` and `subject` as proofs name you; `factors`: your own |
| `POST /factors/computers` | `self.read`, only with a sign-in of the client `koval-cli` | **201** with the `id` of the new factor |
| `DELETE /factors/{id}` | `factor.remove` (`koval-read`), signed by a part opened as `full` | **204**. One of your own; **404** for any other; **409** `last`: the last factor of the last administrator who has used one in the last 30 days |
| `POST /parts` | `self.read`, only with a sign-in of the client `koval-cli` | **201** with `level`, `until`, `idle` (seconds): the administrator's part is open for a fresh key |
| `DELETE /parts` | a request signed by the part | **204**: this part is closed |

**Signed requests.** `POST /parts` takes `key` (a fresh public key), `level` (`full` or `read`) and `proof` (of an added
computer, act `open`). Requests may then carry the header `koval-proof` with that key's signature of method, path with
query, body, time, token and server. Without the header a request is what it always was. With it everything
must be right, else **403**: `part` (not open), `proof` (does not fit, or used before), `clock`. A signature is good once and for
60 seconds. Every signed request is counted in the rate limit, in the room of the person's `koval`; one that is refused, also one
that is sent again, in that of unsigned requests. A part opened as `read` may do two things, whatever the address: `GET` what is
no content (contents are programs, logs, profiles and events), and close itself. All else is **403** `read_only`. `GET /whoami` shows the open part as `part`.

A factor has `id`, `kind` (`computer` or `phone`), `name`, `key` (its key id), `made_at`, `used_at` (or `null`), `works`: `false`
when it was made for another address than the server has now, and `off`: `true` for a phone code after ten wrong ones.

`POST` takes `code` (from the server's administrator), `name` (one line, 1 to 64 characters), `key` (the public key of
ML-DSA-87, base64) and `proof`: the new key's signature of person, name and server (`address#identity`), dated now
(`koval_provenance::proof`, act `enrol`). The proof is checked first; a bad one does not use the code up.

| Status | `reason` | Meaning |
|---|---|---|
| 403 | `code` | not valid for you: wrong, over, used, or made for somebody else. The answer does not say which |
| 403 | `proof` | it does not fit this key, person, name and address |
| 403 | `clock` | the computer's clock is `ahead` seconds before the server's (negative: behind) |
| 403 | `program` | the sign-in was not made with the client `koval-cli` |
| 409 | `known_key`, `too_many` | the key was added before; you have ten computers |
| 422 | `form` | a field has not the right form |
| 429 | `crowded` | too many tries in your name within a minute, and this is no right one, or it was not looked at |
| 503 | `unavailable` | the server's key for codes is missing or wrong; its log says why |

#### The panel's own key

A program's name proves nothing, so the panel has a key of its own (ML-DSA-87). **It gives the panel a protected place and no
right.** Without it the server answers the panel's requests about acts with 403 `place`, and refuses every phone code before
it is looked at or counted.

1. **Make it**, as root: `koval-panel new-key /etc/koval/panel/panel-key`. This writes `panel-key` (0600, one line:
   `koval-panel-key-v1`, a blank, the secret) and `panel-key.pub` (one line: `koval-panel-key-v1.pub`, a blank, the public key in
   base64), and prints the key's id. It never overwrites a file.
2. **Enter its public part**, as root: `server admin panel key /etc/koval/panel/panel-key.pub` ([emergency.md](emergency.md)). It counts at once. The key is
   good only for sign-ins of the program that the role file calls `koval-panel`, whatever its name at the provider. A new key ends the old one and
   every part that was opened through it. `--none` in place of the file takes it away.
3. **koval-panel reads it** from the file in `KOVAL_PANEL_KEY_FILE`, else from the systemd credential `panel-key`
   (`$CREDENTIALS_DIRECTORY/panel-key`). Without either it works as before, without acts and phone codes.

The panel signs a request exactly as an open part does (header `koval-proof`, level `full`, the person's token in it). The
server's name `address#identity` comes from `GET /factors`; ask that first, without a signature: the server knows a person only from
their first request on, and answers a signed one before it with `part`. In Rust: `FactorKey::sign_request` in `koval_provenance::proof`; in the panel
`koval_client::panel_key`, whose signers go into `ApiClient::signed_by`.

**Opening the administrator's part in the panel.** For each session of the panel:

1. Make a fresh pair of keys and keep it in memory only.
2. `POST /parts` with `{"key": …, "level": "full", "phone": "123456"}`, signed with the panel's own key. **201** as for `koval`.
   The key has to be a new one.
3. Sign this session's requests with the fresh key from now on. They have the place and the open part. `DELETE /parts` closes it. After 15 minutes
   without use, 8 hours, a restart, a new panel key, or when the phone code is removed or switched off, the answer is 403 `part`: open it again.

#### The phone code

Six digits, new every 30 seconds ([RFC 6238](https://www.rfc-editor.org/rfc/rfc6238), SHA-1, 160 random bits). It opens the administrator's part in the panel, and in
place of a computer's signature it opens the text of an act, approves, refuses and disowns it: `"proof": {"phone": "123456"}`
([frontends.md](frontends.md)). It never adds a factor: an act that takes only a computer answers `needs_computer` before the code is looked at.

- **Each code works once.** So an act needs two of them, or an open part for the text and a code for the approval. What comes within the same 30 seconds is refused; ask for the next code
  in advance. The code of now counts, the one before and the one after, and only one later than the last used.
- **Ten wrong ones in a row switch it off**; the parts it opened close. Reason `phone_off`, also for right codes, until it is set up again. A code that was used, and
  what is not six digits, is not counted.
- **`koval-wrong-codes: N`**, a header of the answer to a right code: so many wrong ones came since the last right one. **Show it**: "were they yours?"
- After a start of the server only codes that began later count: 30 seconds at most. `GET /factors` has `phone_codes`: whether this server takes
  phone codes at all.

| Address | Body | Gives |
|---|---|---|
| `POST /factors/phone` | `{"code": …}`, a one-time code as for a computer | **201** once with `setup` (the number of this setting up), `secret` (32 characters to type), `otpauth` (the address for a QR code, which the frontend draws) and `until`. Nothing works yet |
| `POST /factors/phone/confirm` | `{"setup": …, "phone": "123456"}`, the first code of the phone | **201** with the `id` of the factor. An earlier phone code of this person ends |
| `DELETE /factors/{id}` | | as for a computer: with the administrator's part open |

Both `POST` take a sign-in of `koval-cli`, or of the panel signed with its key. The secret is good for 10 minutes; ten wrong first codes end it.
It is never shown again: do not keep it, log it or put it into an address.

| Status | `reason` | Meaning |
|---|---|---|
| 403 | `place` | not signed by the panel's key or by an open part: nothing was looked at |
| 403 | `code` | the one-time code is not valid for this person |
| 403 | `wrong_proof` | the phone code is wrong, or was used before: wait for the next one |
| 403 | `phone_off` | switched off after ten wrong ones: it has to be set up again |
| 403 | `no_factor` | this person has no phone code |
| 404 | `not_found` | confirming: nothing waits under this `setup`, or its time is over. Not counted as a wrong code |
| 503 | `unavailable` | the server has no key for phone codes: root sets `KOVAL_PHONE_KEY_FILE` ([install.md](install.md)) |

---

### 4. Webhook Management

Manage webhook notification channels. When build jobs complete (status transitions to `"done"`, `"failed"` or `"cancelled"`), the server POSTs a signed, secure JSON payload to the registered targets. Jobs that a restart of the server ends as `failed` are reported too, at most once, at the next start. Deliveries are not stored: what was on its way when the server stopped is lost. Nothing is sent for a principal that is revoked or has expired, and revoking deactivates its webhooks for good ([section C](#c-revoke-a-bearer-token)).

#### A. Register a Webhook URL
`POST /webhooks`

Registers a new webhook endpoint with a shared HMAC secret.

##### Request Headers
- `Authorization: Bearer <token>` (Required)
- `Content-Type: application/json` (Required)

##### Request Schema (JSON)
- **url** (String, Required): Fully qualified webhook destination URL. Must be `https://` (plain `http://` only if the server sets `KOVAL_WEBHOOK_ALLOW_HTTP=1`), must have no embedded credentials, and must not point at loopback, private, link-local, CGNAT, multicast or other non-public addresses. Hostnames are resolved at delivery time and rejected if any resolved address is non-public; the connection is pinned to the validated address and redirects are not followed. (`KOVAL_WEBHOOK_ALLOW_PRIVATE=1` disables the address check; for development only.)
- **secret** (String, Required): Secret used for signing deliveries, 32 to 256 bytes. Generate it randomly (e.g. `openssl rand -hex 32`). Note: the server stores it in plaintext because HMAC requires the key.

At most 10 active webhooks per token.

Needs the `koval-build` role.

##### Response Schema
- **201 Created**: Webhook successfully registered.
  ```json
  {
    "id": 1
  }
  ```
- **400 Bad Request**: Invalid URL or destination, secret shorter than 32 or longer than 256 bytes, or the per-token webhook limit was reached.
- **401 Unauthorized**: Missing or invalid authentication token.
- **403 Forbidden**: Keycloak token without the `koval-build` role.

##### Example Command
```bash
curl -X POST http://localhost:8080/webhooks \
  -H "Authorization: Bearer $KOVAL_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{
    "url": "https://ci.example.com/hooks/koval",
    "secret": "0123456789abcdef0123456789abcdef0123456789abcdef"
  }'
```

---

#### B. List Active Webhooks
`GET /webhooks`

Returns an array of registered webhooks associated with the authenticated Bearer token. An administrator, too, sees only the webhooks of their own token.

##### Request Headers
- `Authorization: Bearer <token>` (Required)

##### Response Schema
- **200 OK**: Active webhooks retrieved. Returns a JSON array of objects:
  - **id** (Integer): Unique ID of the webhook.
  - **url** (String): Webhook destination URL.
  - **created_at** (String): ISO 8601 creation timestamp.
  - **is_active** (Boolean): Deactivation flag state.
  ```json
  [
    {
      "id": 1,
      "url": "https://ci.example.com/hooks/koval",
      "created_at": "2026-05-17T18:00:00Z",
      "is_active": true
    }
  ]
  ```

##### Example Command
```bash
curl -X GET http://localhost:8080/webhooks \
  -H "Authorization: Bearer $KOVAL_TOKEN"
```

---

#### C. Deactivate a Webhook
`DELETE /webhooks/{id}`

Deactivates and disables a registered webhook by its identifier.

##### Request Headers
- `Authorization: Bearer <token>` (Required)

##### Path Parameters
- **id** (Integer, Required): The unique ID of the target webhook.

##### Response Schema
- **204 No Content**: Webhook successfully deactivated.
- **401 Unauthorized**: Missing or invalid authorization token.
- **404 Not Found**: No webhook matches the provided ID, or the webhook belongs to a different token. Deleting an already deleted webhook succeeds again with 204. *Note: The API returns `404 Not Found` rather than `403 Forbidden` to prevent potential webhook presence discovery leaks.*

##### Example Command
```bash
curl -X DELETE http://localhost:8080/webhooks/1 \
  -H "Authorization: Bearer $KOVAL_TOKEN"
```

---

#### Webhook Delivery Specification

Whenever a job transitions to `"done"`, `"failed"` or `"cancelled"`, the orchestrator schedules asynchronous HTTP POST deliveries:

##### Headers and Signature Verification
Each delivery carries:
* `X-Koval-Timestamp`: Unix time in seconds at which the attempt was signed.
* `X-Koval-Signature`: `sha256=<hex>`, the HMAC-SHA256 (key = your secret) of the string `"<timestamp>" + "." + <raw request body bytes>`.

Receivers must: (1) reject the request if `|now - timestamp| > 300` seconds (replay protection); (2) recompute the HMAC over the timestamp, a dot and the raw body (not re-serialized JSON); (3) compare with the header value in constant time (e.g. `hmac.compare_digest` in Python, `Mac::verify_slice` in Rust, `crypto.timingSafeEqual` in Node). Retries are re-signed with a fresh timestamp.

```python
import hmac, hashlib, time
def verify(secret: bytes, ts: str, sig_header: str, body: bytes) -> bool:
    if abs(time.time() - int(ts)) > 300:
        return False
    expected = "sha256=" + hmac.new(secret, ts.encode() + b"." + body, hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, sig_header)
```

##### Delivery Payload (`WebhookPayload`)
* **job_id** (String): Unique build job UUID.
* **status** (String): The final execution state (`"done"`, `"failed"` or `"cancelled"`).
* **finished_at** (String or Null): ISO 8601 completion timestamp.
* **project** (String): Git repository build URL.
* **sha256** (String or Null): Compilation archive SHA-256 hash (only populated when status is `"done"`).

```json
{
  "job_id": "00000000-0000-0000-0000-000000000000",
  "status": "done",
  "finished_at": "2026-05-17T18:05:00Z",
  "project": "https://github.com/example/project.git",
  "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
}
```

A message with a member `event` is not about the end of a job. There are three. `guard.alert`: what was already built has a
known vulnerability. One message for each comparison that opened alerts, with at most 50 of them (`count` is the number of all).
Like the end of a job it is sent once at most; `GET /guard/alerts` has them all.

`guard.taken_back` goes to the webhooks of administrators only: new advisories no longer say of a part what was found here
([guard.md](guard.md#where-the-data-come-from)). `{"schema": 1, "event": "guard.taken_back", "sent_at", "count", "findings": [{"id",
"component", "version", "severity", "url", "at"}]}`, at most 50 of them.

`guard.server_alert` goes to administrators too: the server's own build images have a known vulnerability that Debian has repaired. The same form;
each of `findings` is a finding with `places` (`image_c`, `image_rust`, `block_<name>`) and `since`.

```json
{"schema": 1, "event": "guard.alert", "sent_at": "2026-12-25T10:00:00+00:00", "count": 1,
 "alerts": [{"id": "GA-7f3a9c10", "state": "open", "project": "https://github.com/example/project", "package": null, "binary": null,
   "finding": {"component": "fips204", "version": "0.5.1", "id": "RUSTSEC-2026-0707", "kind": "vulnerability", "severity": "low",
               "update_to": "0.5.2", "...": "as in a verdict"},
   "opened_at": "2026-12-25T10:00:00+00:00", "closed_at": null, "closed_why": null,
   "builds": [{"job": "...", "git_ref": "main", "commit": "...", "target": null, "machine": "...", "finished_at": "..."}]}]}
```

##### Delivery Retry Policy
If the destination server fails to respond (or returns a status outside the `2xx` range), the orchestrator retries transmission with the following retry pattern:
* **Attempt 1**: Immediate delivery attempt.
* **Attempt 2**: Retried after a **2-second** backoff sleep.
* **Attempt 3**: Retried after a **5-second** backoff sleep.
* Each attempt times out after 5 seconds. After 3 failed attempts, the notification is abandoned.

---

### 5. Account Management

Who may come in is decided at the identity provider. These endpoints let an administrator see who has used KOVAL, block an account here and unblock it.

> [!IMPORTANT]
> The caller must be an administrator: a token with the `koval-admin` role, or a break-glass token.

#### B. List Accounts
`GET /admin/tokens`

##### Request Headers
- `Authorization: Bearer <token>` (Required)

##### Response Schema
- **200 OK**: a JSON array of the principals of the identity provider that have used KOVAL (blocked ones too) and of a break-glass token that still works:
  - **id** (Integer): row id.
  - **name** (String): `oidc:` plus the preferred user name, or `break-glass`.
  - **created_at** (String): ISO 8601.
  - **oidc** (Boolean): `true` for a principal, `false` for break-glass.
  - **active** (Boolean): `false` for a blocked principal.
  ```json
  [{ "id": 2, "name": "oidc:alice", "created_at": "2026-12-25T18:05:00Z", "oidc": true, "active": true }]
  ```
- **401 / 403**: not authenticated / not an administrator.

```bash
curl -X GET http://localhost:8080/admin/tokens -H "Authorization: Bearer $KOVAL_TOKEN"
```

---

#### C. Block an Account
`DELETE /admin/tokens/{id}`

Blocks a principal, or ends a break-glass token, by its id.

##### Request Headers
- `Authorization: Bearer <token>` (Required)

##### Path Parameters
- **id** (Integer, Required): the row id of section B.

Revoking a principal blocks that user or service account in KOVAL (restore with section D); revoking a break-glass token is permanent.

Revoking also ends the principal's work, in one step:

- Waiting jobs end `cancelled`. No job of the principal starts afterwards.
- Running jobs are stopped as by a cancel request (section 3e) and end `cancelled`. A job that is already signing its result finishes as `done`.
- The principal's webhooks are deactivated. No new delivery starts, also not for the jobs named above; a delivery already on its way may still arrive.

These jobs have `error_msg` `KV-C0001: cancelled: the account that asked for it is not active`, which an administrator reads with `GET /admin/build/{id}/status`. Other accounts keep their jobs and webhooks. A request that was being handled during the revocation is answered `401`.

##### Response Schema
- **204 No Content**: revoked.
- **401 Unauthorized**: Missing or invalid authentication token.
- **403 Forbidden**: Access denied — Administrator privileges required.
- **404 Not Found** (`KV-N0001`): No row with this id.
- **409 Conflict** (`KV-U0004`), nothing was done; `text` says it in both languages, `reason` is
  `admin_lock` (an administrator with an added computer: ask for the act [`admin.lock`](frontends.md)),
  `last` (the last administrator) or `program` (a service account does not block administrators). Break-glass blocks them all.

##### Example Command
```bash
curl -X DELETE http://localhost:8080/admin/tokens/2 \
  -H "Authorization: Bearer $KOVAL_TOKEN"
```

---

#### D. Restore a Blocked Account
`POST /admin/tokens/{id}/restore`

Unblocks a principal that an administrator revoked with `DELETE /admin/tokens/{id}`. Admin only. The server records who restored it and when.

A restored principal can use Koval again. Cancelled jobs stay cancelled and deactivated webhooks stay deactivated: start the jobs and register the webhooks again.

- **204 No Content**: restored (also when the row was not blocked).
- **400 Bad Request** (`KV-U0004`): the row is no principal; a revoked token stays revoked.
- **401 / 403**: not authenticated / not an administrator.
- **404 Not Found**: no such row.
- **409 Conflict** (`KV-U0004`): the account was blocked at this very moment; nothing was changed, ask again.

```bash
curl -X POST http://localhost:8080/admin/tokens/7/restore -H "Authorization: Bearer $KOVAL_TOKEN"
```

#### Requests for access

Somebody who can sign in at the provider but has no role here asks for one with an *invitation password* that an administrator gave them. Asking gives no right: roles come only from the provider or from root's [role file](roles.md). Every answer has `Cache-Control: no-store`. Times are seconds since 1970.

**For the person** (an install pass, a service account and break-glass get `403`, a blocked account `401`):

- `GET /access/request`: `{"schema": 1, "issuer", "number", "has_role", "waiting_since"}`. `number` is what an administrator needs to know; `waiting_since` is `null` when no request waits.
- `POST /access/request` with `{"password": "…"}` (capitals, dashes and blanks do not matter): `201` `{"schema": 1, "id", "number"}`. The password is then used up and the administrators see the request. A refusal is the usual error body with one field more, `reason`:

| Status | `reason` | Meaning |
|---|---|---|
| `403` | `wrong_password` | wrong, used, withdrawn or older than 7 days: always the same answer |
| `403` | `unusual_number` | the provider's number for this person cannot be shown as it is |
| `409` | `waiting` | a request of this person waits already; the password was not used |
| `409` | `has_role` | they have a role and need no request |
| `429` | `too_many_wrong` | five wrong ones from this account within 24 hours; not even a good one is looked at (`Retry-After: 86400`, the longest it can take) |
| `429` | `address` | five refused tries from this address within a minute (`Retry-After: 60`; behind a proxy see `KOVAL_TRUSTED_PROXY`) |

**For administrators:**

- `POST /admin/access/invitations` with `{"label": "for whom"}` (`label` optional, at most 80 characters are kept): `201` `{"schema": 1, "id", "password", "expires_at"}`. **The password is shown this one time.** `403` for a service account and break-glass, and when a newer sign-in of the administrator came without the role (`message` says so; `reason` `role_lost` only when both tokens were issued in the same second); `409` `too_many_open` with twenty open ones.
- `GET /admin/access/invitations`: the newest 200 of everybody, `[{"id", "state": "open"|"used"|"withdrawn"|"expired", "made_by", "label", "made_at", "expires_at", "used_at", "note"}]`. `made_by` is the id in `GET /admin/tokens`; `note` is `reused` when somebody typed a used password again, so others may know it.
- `DELETE /admin/access/invitations/{id}`: `204`; `404` if there is no open one with this number.
- `GET /admin/access/requests`: `{"schema": 1, "mail_server", "mail_trouble", "requests": [...]}`, each request `{"id", "issuer", "subject", "name", "email", "email_verified", "invitation", "invitation_label", "invited_by", "made_at", "role_entry", "mail"}`. `name` and `email` are what a stranger typed at the provider and prove nothing. `role_entry` is the line for `people` in the role file, with an empty list of roles. `mail` is `waiting`, `sent`, `failed` or `null` (no letter: no mail server, no administrator wants one ([notices.md](notices.md)), or the request is only some seconds old); `mail_trouble` is the last reason why a letter could not be sent.
- `DELETE /admin/access/requests/{id}`: dealt with; `204` or `404`. It tells the person nothing. A request also closes by itself when the person signs in with a role.

Open invitations of an administrator end when the account is blocked, and when the server sees a newer token of theirs without the role.

#### What root did on the server

Root on the server can act past the administrators ([emergency.md](emergency.md)). **Every administrator is to be shown that
until just this person has seen it**, in `koval` and in every other frontend that an administrator uses.

- Every answer to a person with `audit.read:all` has the header `koval-root-acts: N` while there are N acts that this person
  has not seen (not on status polls). Without the header there is nothing to show.
- `GET /admin/root-acts`: what this person has not seen yet, oldest first, at most 100:
  `{"schema": 1, "unseen": N, "acts": [{"id", "at", "act", "name", "by", "release", "sudo_claims", "text": {"en", "pl"}}]}`.
  With `?all=true` everything, newest first, 100 at a time; go on with `&before=ID`. Reading marks nothing.
  - **act**: an act such as `plugin.authorize`, `rights.grant` or `admin.lock`, or `plugin.stop`, `break-glass`, `factor.code`,
    `key.revoke`. New words may come.
  - **by**: `root`, or `release list`: then **release** names the release whose list named the plugin, and no person read the
    text. Show the acts of one release as one line, so that the others stay rare.
  - **sudo_claims**: the name that `sudo` gave, or `null`. Say that it is a claim: whoever is root can write any name.
  - **text**: what root was shown, whole. Words of strangers in it are cleaned as in the text of an act.
- `POST /admin/root-acts/seen` with `{"ids": [1, 2]}`: this person has seen **just these**; send only ids that stood on the screen,
  and never for a program that merely read them. `200` `{"schema": 1, "unseen": N}`. People only. Whoever has added a computer
  needs the administrator's part open; else `403` with `reason` `part`, and the acts go on being shown.

---

### 6. Job Listing

Query compilation histories.

#### List Recent Compilation Jobs
`GET /jobs`

Retrieves the last 50 build jobs submitted by the authenticated token, newest first. Only your own jobs are listed, also for an administrator. `GET /admin/jobs` lists the last 50 of everybody (action `job.read:all`, otherwise `403`), in the same form.

##### Request Headers
- `Authorization: Bearer <token>` (Required)

##### Response Schema
- **200 OK**: List of compilation summaries successfully retrieved. Returns a JSON array of objects:
  - **id** (String): Unique job UUID.
  - **project** (String): Project repository URL.
  - **git_ref** (String): Target branch/tag/hash.
  - **status** (String): Compilation state (one of `"queued"`, `"building"`, `"done"`, `"failed"`, `"cancelled"`).
  - **queued_at** (String): ISO 8601 submission timestamp.
  - **started_at** (String or Null): ISO 8601 start timestamp.
  - **finished_at** (String or Null): ISO 8601 completion timestamp.
  ```json
  [
    {
      "id": "00000000-0000-0000-0000-000000000000",
      "project": "https://github.com/example/project.git",
      "git_ref": "main",
      "status": "done",
      "queued_at": "2026-05-17T18:00:00Z",
      "started_at": "2026-05-17T18:00:05Z",
      "finished_at": "2026-05-17T18:05:00Z"
    }
  ]
  ```

##### Example Command
```bash
curl -X GET http://localhost:8080/jobs \
  -H "Authorization: Bearer $KOVAL_TOKEN"
```

---

### 7. Root

`GET /` answers one line of text. The server has no web page of its own: the panel is the program `koval-panel`
([panel.md](panel.md)). Until 2026-12-23 an older page stood at `/` and `/ui`.

---

### 8. Smart Installer Endpoints

Orchestrates the dynamic hardware profiling, build enqueuing, and download pipeline.

### Installing on another computer

A computer that holds no login gets one build through a code.

1. A person signed in with their own account and the build role makes a code for **one project and ref**, in the panel or with `koval install-code` (`POST /install-codes`). Break-glass and service accounts cannot.
2. On the other computer: `curl -fsS 'SERVER/install/PROJECT?ref=R' | sh`. The script shows the server and the project and asks for the code (without a terminal: `KOVAL_INSTALL_CODE`).
3. The script exchanges the code (`POST /install-pass`) for an **install pass**, shows who made the code (that account receives the computer's description, and what is installed is their build), and waits for Enter.

The code is 8 characters of 32 (no `0 1 I O`), shown `XXXX-XXXX`, typed in any letter case, valid 10 minutes, once. A new code for the same project replaces the old one; 5 codes of a person can wait at the same time, and a person gets 10 passes an hour. The server keeps only an HMAC of a code, under a key in its memory: a restart ends waiting codes.

The pass lives 60 minutes at most, and 15 minutes after its result was downloaded or its build failed. It reaches `POST /forge/install` (once; project and ref come from the pass, whatever the request says; the same request again answers the same job, another one `409`) and `GET /build/{id}/status`, `/binary`, `/provenance` of that job. The status it gets is short: `status`, and when there is one `error_msg` (one printable line) and the same in Polish as `error_msg_pl`, `artifact_sha256`, `glibc_required`. Everything else refuses it. The job is the person's. It ends at once when the pass is withdrawn or the account is blocked (the waiting or running job stops too), and when the server sees a newer token of the person without the build role, or without any role of KOVAL. Newer means issued later (`iat`): an older token that is still valid makes no code after that, also after a restart of the server; one issued after the role was given back does. A role taken away at the identity provider is otherwise not seen until then.

Wrong codes are limited to 5 a minute per address (IPv6: per /64); there is no limit for the whole server, so that nobody can switch pairing off. Behind a reverse proxy all clients share the proxy's address: set `KOVAL_TRUSTED_PROXY` to that address, and the server counts the last `X-Forwarded-For` entry (with or without a port). The command names `KOVAL_PUBLIC_URL`, else the address the request came to; set the former when the panel reaches the server on another address than other computers do.

#### `POST /install-codes`
Body `{"project": "https://…", "ref": "main"}` (`ref` optional: the default branch). `201` `{"id", "code", "expires_in": 600, "server", "project", "ref", "command"}`; `400` bad project or ref; `403` not a person who may build, or a newer token of theirs came without the build role; `429` five codes waiting.

#### `GET /install-codes`, `DELETE /install-codes/{id}`
One's own codes and passes of the last hour and the living ones: `{"id", "state": "code"|"pass"|"ended", "project", "ref", "made_at", "made_from", "expires_in", "used_from", "job_id", "note"}`; `note` says why one was refused or ended. `DELETE` answers `204`, `404` for somebody else's.

#### `POST /install-pass` (public)
Body `{"code", "project", "ref"}`. `200` `{"pass", "maker", "expires_in": 3600}`. A wrong, used, expired or other project's code all get the same `403`; `429` after too many. `415` for a `Content-Type` other than `application/json`; that is no try.

---

#### Download Rendered Installer Script
`GET /install/{project}`

Generates and serves a POSIX-compliant shell script configured specifically for the target project.

##### Path Parameters
- **project** (String, Required): URL-encoded `https://` repository URL (e.g. `https%3A%2F%2Fgithub.com%2Fexample%2Fproject`); a job for any other URL fails. Public endpoint: no token is needed to download the script.

The script holds no secret. Run, it asks for a **one-time code** ([below](#installing-on-another-computer)), or takes `KOVAL_TOKEN` from the environment (automation: a short-lived access token of a service account; a build longer than the token's life ends with `401`). `?token=` was removed and answers `400`.

##### Query Parameters
- **ref** (String, Optional): Git branch, tag, or commit reference to compile (default: `"HEAD"`, the project's default branch).
- **probe** (String, Optional): how long the installer lets the probe measure, exactly `quick`, `standard` or `full` (anything else: **400**). The user's `KOVAL_PROBE_LEVEL` overrides it. Without it the user is asked when the server has `KOVAL_ASK_PROBE_LEVEL=1` (default off) and there is a terminal; else `quick`. The script's messages follow the user's locale, or `KOVAL_LANG`.

The script runs on Linux where `uname -m` says `x86_64`, `aarch64`, `i686` or `armv6l`; elsewhere it stops with "Unsupported architecture".

##### Input validation
All values are validated before rendering and rejected with **400 Bad Request** otherwise, and are emitted into the script as single-quoted shell literals:
- **project**: 1-2048 chars from `[A-Za-z0-9._~:/@+-]`, and the rules of [Source addresses](#source-addresses).
- **ref**: same rules as git refs for builds (`[A-Za-z0-9._/-]`, max 256, no leading `-`, no `..`).
- **Host header**: `host[:port]` (a name of `[A-Za-z0-9.-]`, an IPv4 address or an IPv6 one in brackets; max 255). The script names the server with `https`, and with `http` only for this computer (`localhost`, `127.0.0.1`, `[::1]`). If the server environment variable `KOVAL_PUBLIC_URL` (e.g. `https://koval.example.com`) is set, it is used as the server URL instead of the Host header.

##### Response Schema
- **200 OK**: Returns shell installer script as `text/x-shellscript`. It is made for the `Host` of the request, so caches must not keep it (`Cache-Control: no-store`, `Vary: Host`).

##### What the script checks
- **Checksum.** The SHA-256 of the downloaded archive is compared with the one the server states, computed by `sha256sum`, `shasum`, `openssl` or `busybox`. Without any of them the script stops before it measures or builds. It also stops when the server states none. `KOVAL_ALLOW_NO_CHECKSUM=1` accepts such an unchecked download; it never accepts a checksum that differs. An equal checksum finds transfer damage, not who made the file.
- **Signature.** When `koval` is installed and `trusted-keys.json` is next to its config file (`KOVAL_CONFIG`, else `~/.config/koval/`), the script runs `koval verify` on the archive and the provenance bundle of the job ([provenance.md](provenance.md)). A failed check, or no bundle, installs nothing. Otherwise the script says that the signature was **not** checked, how to check it, and prints `Program:` instead of "Ready, run it". The check does not compare the project or commit named in the statement. The script itself comes from the server and is not signed, so its check cannot protect from a server that sends another script. The hardware probe it runs first is not checked.
- **Archive.** Only files, directories and links to a file in the same directory are accepted, with relative names of printable ASCII characters (without `\` and `>`); no hard links, devices or set-uid and set-gid files, and no directory that its owner cannot read, write and enter. The archive is unpacked into a new empty directory and nothing is installed unless all of it passes.
- **What is there already.** The script asks one question, with a list, when the archive holds any of these:
  1. a program whose name a command already has, in the target directory or elsewhere in `PATH` (with `sudo` also in the directories of the system);
  2. a library with the name of one that the system has elsewhere. The names of the files count, and with glibc also the names written in the libraries (soname, read by `ldconfig -nNXv`). In a home this matters once `~/.local/lib` is in `LD_LIBRARY_PATH`; the script asks whether it is or not. An archive with a library that has a path in place of that name is refused;
  3. a file that something starts or loads by itself: `lib/systemd`, `share/systemd`, any `autostart/`, `share/applications`, `share/dbus-1`, `share/polkit-1`, and in `lib/` the directories `udev`, `tmpfiles.d`, `sysusers.d`, `modules-load.d`, `sysctl.d`, `binfmt.d`, `environment.d`, `confexts` and `userdb`. Also what a language runs at every start: for Python `*.pth` and `*.start` directly in a `site-packages` or `dist-packages` directory, and `sitecustomize` and `usercustomize` (`.py` or any other form) there and beside the standard library ([`site`](https://docs.python.org/3/library/site.html)); `sitecustomize.pl` of Perl; `share/fish/vendor_conf.d` of fish. In a home an entry of the menu (`share/applications/*.desktop`) is asked about only when the system has one with the same desktop file ID (`kde/b.desktop` and `kde-b.desktop` are the same) in a directory of `XDG_DATA_DIRS`, `/usr/local/share`, `/usr/share` or those of flatpak and snap;
  4. a file or link that exists and that the script did not put there itself for this project from this server; with `sudo` also a link that `ldconfig` would lead to a new library.

  Not asked about: new headers and static libraries with the name of one the system has. Compilers can take them first (`/usr/local/include` goes before `/usr/include`). Nor files that single programs load by themselves, such as `site-start.el` of Emacs: no list of those is complete.

  At most 10 names of each kind are shown, then a number; `l` shows all. Without a terminal nothing is installed, and the script prints the line that accepts: `curl ... | KOVAL_INSTALL_REPLACE='ls files:0123456789abcdef0123456789abcdef' sh`. Up to 10 commands stand there by their names; everything else is one word, made from the SHA-256 of exactly that list, the server and the project, so it accepts no other list. The files the script installs are written down (SHA-256, server, project, path) in `~/.local/state/koval/installed-files`, with `sudo` in `/var/lib/koval-installer/files`. What still agrees with a line there is updated without a question. An existing link is replaced, not written through; a directory in the place of a file, or the reverse, ends the script before anything is installed.
- **Nothing is run.** While it installs, the script starts no program of the archive.
- **Addresses.** Everything is asked for at the server's own address. A redirect ends the script. BusyBox `wget` follows redirects by itself, so there the first request holds no secret and must come back without a redirect; a server that redirects only later requests is not noticed before they were sent on. A BusyBox `wget` without the option `-S`, used with `http_proxy`, shows no redirect at all. `~/.curlrc` is not read; proxies are taken from the environment.
- **An end in the middle.** A script that arrived in part does nothing. When it is stopped (Ctrl+C, a closed terminal, `kill`), it removes its temporary folder and ends with that signal. When the shell is bash and no longer reacts to Ctrl+C, it is killed after 5 seconds; then a half-copied `*.koval-new` file can stay beside the target.
- **Words of the server.** The message of a failed build and other answers are printed without control characters; characters other than ASCII and the letters U+00C0 to U+017F are shown as `?`.
- **Restart of the server.** A status request that fails is repeated, up to 60 times with 2 seconds between them.

##### Example Command
```bash
curl -s "http://localhost:8080/install/https%3A%2F%2Fgithub.com%2Fexample%2Fproject?ref=main" | sh
```

---

#### Download Static Hardware Probe
`GET /probe/static/{arch}`

Public endpoint. Serves a pre-built static `musl` build of the hardware profiling probe for client architectures (built by `scripts/build-probes.sh`).

##### Path Parameters
- **arch** (String, Required): Target CPU architecture, one of `"x86_64"`, `"aarch64"`, `"i686"` or `"armv6"`.

##### Response Schema
- **200 OK**: Serves the binary over `application/octet-stream`.
- **400 Bad Request**: Unsupported architecture.

##### Example Command
```bash
curl -sL http://localhost:8080/probe/static/x86_64 -o koval-probe
```

---

#### Optimal Build Request / Forge Install
`POST /forge/install`

Accepts a hardware profile from the client probe and enqueues a standard build job (no PGO; no cross target other than the 32-bit one below). If an identical build is in the caller's own cache, the worker finishes the job immediately from the cache. Needs the `koval-build` role.

##### Request Headers
- `Authorization: Bearer <token>` (Required)
- `Content-Type: application/json` (Required)

##### Query Parameters
- **project** (String, Required): `https://` URL of the repository ([Source addresses](#source-addresses)).
- **ref** (String, Required): Target Git branch/tag/hash.
- **binary**, **package** (String, Optional): same meaning and rules as in `POST /build`.
- **target** (String, Optional): only `i686-unknown-linux-gnu`. The install script sends it when the machine's userland is 32-bit (`getconf LONG_BIT`).

##### Request Body
JSON object representing the hardware profile collected by the client probe (the `hardware` object of `POST /build`; see [hardware-profile.md](hardware-profile.md)).

##### Response Schema
- **200 OK (Cache Miss)**: Job successfully enqueued.
  ```json
  {
    "status": "building",
    "job_id": "00000000-0000-0000-0000-000000000000"
  }
  ```
- **400 Bad Request**: Invalid `binary`, `package` or `target`.
- **401 Unauthorized**: Missing or invalid Bearer token.
- **403 Forbidden**: Keycloak token without the `koval-build` role.
- **422 Unprocessable Entity**: The body is not a valid hardware profile.
- **429 Too Many Requests**: Token rate limit exceeded.
- **503 Service Unavailable**: Build queue is full.

##### Example Command
```bash
curl -X POST "http://localhost:8080/forge/install?project=https%3A%2F%2Fgithub.com%2Fexample%2Fproject&ref=main" \
  -H "Authorization: Bearer $KOVAL_TOKEN" \
  -H "Content-Type: application/json" \
  -d @profile.json
```

---

### 9. Profile-Guided Optimization (PGO)

Manage Profile-Guided Optimization workflows, profile uploading, and retrieving merged `.profdata` profiles.

#### A. Upload Raw Profiles & Trigger Optimization
`POST /pgo/profiles/{instrument_job_id}`

Uploads one or more raw `.profraw` profiling files generated from executing an instrumented binary, merges them using `llvm-profdata`, and automatically triggers a new optimization compilation job.

##### Request Headers
- `Authorization: Bearer <token>` (Required)
- `Content-Type: multipart/form-data` (Required)

##### Path Parameters
- **instrument_job_id** (String, Required): The UUID of the successfully completed `"pgo_instrument"` build job that generated the binary.

##### Request Body
Multipart form-data containing 1 to 32 files under the field name `profile` (parts without a file name are ignored). All uploaded files must end with the `.profraw` extension. Several files may have the same name; all of them are merged. Each upload is merged on its own: it does not add to the files of an earlier upload, so send every profile you want used in one request. The merged profile of the instrumentation job is the one of its last successful upload.

The optimization build inherits the instrumentation job's project, hardware profile, `target`, `binary`, `package`, CMake arguments and other build options; the request cannot change them. It builds the commit the instrumented job built: its `git_ref` is that commit, also when the branch has moved since. If the repository no longer serves the commit, the optimization build fails.

##### Response Schema
- **202 Accepted**: Raw profiles are successfully validated, written, and merged. A new `"pgo_optimize"` job is queued.
  ```json
  {
    "merged_profile_url": "/pgo/profiles/00000000-0000-0000-0000-000000000000/merged.profdata",
    "optimization_job_id": "00000000-0000-0000-0000-000000000000"
  }
  ```
- **400 Bad Request**: A file without the `.profraw` extension, no files, more than 32 files, a broken or incomplete multipart body, the job is not a `pgo_instrument` job, the instrumentation job is not `done` yet, or it was recorded by an older server that did not keep its target, binary, package or commit (start the instrumented build again). A refused upload leaves no files behind.
- **401 Unauthorized**: Missing or invalid Bearer token.
- **403 Forbidden**: Keycloak token without the `koval-build` role.
- **404 Not Found**: The instrumented job does not exist or belongs to another token (also for administrators).
- **503 Service Unavailable**: Build queue is full.

##### Example Command
```bash
curl -X POST http://localhost:8080/pgo/profiles/00000000-0000-0000-0000-000000000000 \
  -H "Authorization: Bearer $KOVAL_TOKEN" \
  -F "profile=@default_123.profraw" \
  -F "profile=@default_456.profraw"
```

---

#### B. Download Merged PGO Profile
`GET /pgo/profiles/{instrument_job_id}/merged.profdata`

Downloads the merged binary profile data (`merged.profdata`) compiled from the raw uploads. When a plugin that took part in the instrumented build is blocked now: `409`, as for its program, unless the request says `?accept_blocked=true`.

##### Request Headers
- `Authorization: Bearer <token>` (Required)

##### Path Parameters
- **instrument_job_id** (String, Required): The UUID of the completed instrumentation job.

##### Response Schema
- **200 OK**: Profile exists. Downloaded as a raw binary octet stream.
  - **Headers**:
    - `Content-Type: application/octet-stream`
- **401 Unauthorized**: Missing or invalid Bearer token.
- **404 Not Found**: No merged profile for this job ID, the job belongs to another token, or the profile was not generated yet.

##### Example Command
```bash
curl -X GET http://localhost:8080/pgo/profiles/00000000-0000-0000-0000-000000000000/merged.profdata \
  -H "Authorization: Bearer $KOVAL_TOKEN" \
  -o merged.profdata
```

---

### Guard

Known vulnerabilities in what is built: [guard.md](guard.md). Texts of advisories and names of parts are strangers' words; the server
removes control and direction characters and cuts them, a client still has to treat them as data.

| Address | Answer |
|---|---|
| `GET /guard/status` | The state of the data (`database`), the last update (`last_update`: `tried_at`, `ok`, `problems`, `waiting`, `less`; null when no update left a word), the server's `policy`, `builds_compared_at` (since when the stored builds are compared with the present data), and for the caller `open_alerts` and `builds_without_list`. With `job.read:all` also `taken_back`, when there is any: findings about parts of builds here that new data no longer make; and `server`: what the server itself runs, with `things`, `compared`, `not_compared_count` (packages about which the data say nothing), `findings` (those that have a repair, with `places` and `since`) and `without_repair` ([guard.md](guard.md#what-the-server-itself-runs)) |
| `GET /build/{id}/guard` | `guard` and `guard_now` as in the status, and `components`: every part of the program, with `tests_only: true` for one that only the tests use; a finding has the same member |
| `GET /guard/alerts` | The open alerts, the worst first, at most 500; `?closed=true` also those that are over (`closed_why`: `rebuilt`, `allowed` or `advisory_changed`). Under `/admin` with `owner`, the number and name of the account |
| `GET /guard/exceptions` | What is accepted, with `reason`, `until`, `by_admin` and `active`. For 30 days also what ended with the right of the one who gave it (`ended_why`: `right_lost`, `account_blocked`, `provider_changed` or `token_over`). Under `/admin` with `given_by`, the number and name of the account |
| `POST /guard/exceptions` | `{"project", "package"?, "binary"?, "advisory", "component", "version", "reason", "until"}`; `201` with the exception. `400`: a rule of [guard.md](guard.md#accepting-an-advisory-for-a-time) is broken. `403` with `KV-G0003`: the right `guard.allow` is missing (`koval-build` does not have it); this holds also for `allow` in the body of `POST /build` and `POST /plan`. `403`: the server's policy is `deny` (then only under `/admin`) |
| `DELETE /guard/exceptions/{id}` | `204` |

**`guard` in the body of `POST /build` and `POST /plan`**: `{"policy": "deny", "allow": [{"advisory", "component", "version", "reason", "until"}]}`,
both optional. The policy can only be stricter than the server's. What a build accepts is kept as an exception for the program; a plan keeps nothing.

**A verdict**: `policy`, `verdict`, `refused`, `code` (`KV-G0001` or `KV-G0002`, when refused), `reasons`, `database`, `compared`,
`not_compared_count` with the first 100 in `not_compared`, `findings_count` with at most 200 in `findings`, `problems` (lists that could
not be read) and `not_examined` (what this version does not look at). `refused` and the counts are of all.

| `verdict` | Meaning |
|---|---|
| `refused` | the policy stopped the build |
| `found` | there are known advisories |
| `allowed` | only accepted ones are left |
| `none_known` | every part was compared, nothing is known |
| `none_known_partial` | nothing is known, but some parts were not compared |
| `nothing_identified` | no part was compared |
| `not_checked` | policy `off`, or no usable data |

`database.stale: true` says that the data are old, whatever the verdict. A `finding` has `component`, `version`, `id`, `aliases`, `kind`
(`malicious`, `vulnerability`, `notice`), `severity` (`unrated` is not low), `summary`, `fixed`, `update_to` (the lowest repaired version of
which the lists say nothing bad; `null` when there is none, also when `fixed` has a version that ends this finding alone), `possible` (only name and version agree), `refuses`, `allowed` and `url`.
