# Implementation Plan

Reference baseline: upstream Goss `v0.4.10` (`3ff92c1224f06c3ee08a17bd58f03948d798b392`).

## Stages

- [x] **Stage 0 — Baseline, contract, and inventory**
  - Pin upstream `v0.4.10` source and verify release archive SHA-256 checksums.
  - Inspect all upstream packages (`cmd/goss`, root, `resource`, `matchers`, `system`, `outputs`, `util`, `testdata`, `extras`, `integration-tests`).
  - Create `.gitignore`, `LICENSE`, `NOTICE`, `UPSTREAM.md`, `docs/COMPATIBILITY.md`, `PLAN.md`.
- [x] **Stage 1 — Core Cargo scaffold, CLI, result model, loader, matcher engine**
  - Configure Cargo package (edition 2024, MSRV 1.88.0, pinned toolchain 1.99.0, path remapping for release builds, clippy/fmt settings).
  - Implement typed error model, config model, YAML/JSON loader with attribute whitelisting and safety caps, recursive `gossfile` imports with glob & depth limit (50), merge semantics, Go duration parser.
  - Implement full matcher AST, transformers (`to-string`, `to-numeric`, `to-array`, `reader-to-string`, `gjson`), `have-patterns`, `semver-constraint` (`blang/semver/v4` ranges), bipartite matching for `contain-elements` / `consist-of`, unified diff.
  - Verify all 16 upstream golden matcher fixture outputs byte-for-byte.
- [x] **Stage 2 — Go `text/template` compatibility, vars, and `render`**
  - Implement lexer, parser, AST, and evaluator covering Go `text/template` grammar, whitespace trimming (`{{-`/`-}}`), `missingkey=error`, pipelines, variables (`:=` / `=`), `if`/`else if`/`else`, `range` (with `break`/`continue`/`else`), `with`/`else with`, `define`/`template`/`block`, comments, raw strings, char literals.
  - Implement `.Vars`, `.Env`, standard Go template builtins, all Goss custom functions (`mkSlice`, `readFile`, `getEnv`, `regexMatch`, `toUpper`, `toLower`, `findStringSubmatch`), and 100+ Sprig v3 core functions.
  - Implement `render` (`-d/--debug`) and verify against upstream oracle in differential tests.
- [x] **Stage 3 — System and network resource providers & `validate` engine**
  - Implement trait-based `SystemProvider` + mockable sub-traits and native Linux/Unix/Windows implementations for all 16 resource types: `file`, `package` (`dpkg`, `rpm`, `apk`, `pacman`), `service` (`systemd`, `systemdlegacy`, `upstart`, `alpineinit`, `init`), `port` (`/proc/net/*` + inode->pid), `addr` (TCP/UDP/local-address/timeout), `user`, `group`, `command` (process-group kill on timeout + output caps), `dns` (system resolver + RFC 1035 wire client for A/AAAA/PTR/CNAME/MX/NS/SRV/TXT/CAA), `process` (`/proc/<pid>/stat` + Windows snapshot), `kernel-param` (`/proc/sys/*`), `mount` (`/proc/self/mountinfo` + `statfs`), `interface` (`getifaddrs` + MTU), `http` (`rustls` + `ring`, mTLS, custom CA, proxy, redirects, Basic Auth, headers), `gossfile`, `matching`.
  - Implement bounded worker-pool concurrency (`--max-concurrent`), `--retry-timeout`, `--sleep`, exit codes (`0`, `1`, `2`, `3`, `78`), STDIN (`-g -`), and alpha flag gating on Windows/macOS (`--use-alpha` / `GOSS_USE_ALPHA`).
- [x] **Stage 4 — `add`, `autoadd`, all 9 output formatters, and `serve`**
  - Implement all 9 formatters (`rspecish`, `documentation`, `json`, `junit`, `nagios`, `prometheus`, `silent`, `structured`, `tap`) and all 5 format options (`sort`, `pretty`, `perfdata`, `verbose`, `exclude_raw`) plus ANSI color rules.
  - Implement `serve` (`/healthz` configurable endpoint, `/metrics` Prometheus endpoint, `Accept` content negotiation including `application/vnd.goss-*`, TTL result cache with singleflight locking, graceful shutdown).
  - Implement `add` (all 15 resource subcommands, `--exclude-attr` glob matching, resource-specific flags, preserving existing `title`/`meta` and unrelated entries, atomic safe file write, empty-config guard) and `autoadd` (with process-owned listening port discovery).
- [x] **Stage 5 — Wrappers, containers, cross-builds, property/fuzz tests, security, benchmarks**
  - Include upstream `extras/dgoss`, `extras/dcgoss`, `extras/kgoss` wrappers (LF-normalized via `.gitattributes`, syntax-checked via `bash -n`) and multi-stage `Dockerfile` (static musl build, non-root `scratch` image). *(Live Docker/Compose/K8s execution deferred to environments with a running daemon/cluster.)*
  - Build and verify native Linux `x86_64` GNU, Linux `x86_64` musl (static-pie), Linux `aarch64` musl (static, executed under `qemu-aarch64-static`), and Windows `x86_64` GNU release binaries.
  - Pass differential suite against pinned Go `v0.4.10` oracle (74/74 on Linux GNU & static musl; 69/69 on Windows), including `add`/`autoadd` bidirectional round-trip and `serve`.
  - Add `proptest` property tests, `fuzz/` targets with deterministic smoke test (`tests/fuzz_smoke.rs`), Criterion microbenchmarks, and end-to-end benchmarks against Go `v0.4.10` (`docs/BENCHMARKS.md`).
- [x] **Stage 6 — Documentation, CI, packaging, audits, and final verification**
  - Complete `README.md`, `docs/SECURITY.md`, `docs/MIGRATION.md`, `docs/COMPATIBILITY.md`, `docs/BENCHMARKS.md`, `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `deny.toml`, `rust-toolchain.toml`, `.gitattributes`.
  - Run `cargo fmt --check`, `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`, `cargo test --locked --workspace --all-features`, `cargo test --locked --workspace --doc`, `cargo build --locked --release`, `cargo audit` (0 vulnerabilities), license/source policy audit via `cargo metadata` (`cargo-deny` binary unavailable locally; enabled in CI), and local-path leak scans on release binaries.
  - Package release artifacts in `artifacts/0.4.10/` with `SHA256SUMS.txt`, CycloneDX 1.5 `sbom.cdx.json`, and `THIRD_PARTY_LICENSES.md`. Publish testing summary in `docs/TESTING.md`.
