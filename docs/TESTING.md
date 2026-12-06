# Testing & Verification Report

This document summarizes the test suites, differential verification harness, fuzzing targets, and security/policy audits executed for `goss-rs` `0.4.10` against pinned upstream **Goss `v0.4.10`** (`3ff92c1224f06c3ee08a17bd58f03948d798b392`).

## 1. Test Suites Overview

| Suite | File(s) | Cases | Scope |
| --- | --- | ---: | --- |
| Library unit tests | `src/**/*.rs` | 32 | Durations, logging, vars merging, template lexer/parser/eval/Sprig/Goss funcs, `gjson`, `semver`, `have-patterns`, Kuhn bipartite matching, unified diff, `/proc` parsers (`port`, `process`, `mount`, `user_group`), package manager parsers (`dpkg`, `rpm`, `apk`, `pacman`), `kernel-param` traversal guard, HTTP header canonicalization, DNS helpers, `serve` content negotiation |
| CLI & live HTTPS TLS | `tests/cli_and_tls.rs` | 2 | `--version`, `-v`, `h` alias, `completion`, Windows/macOS alpha gate, STDIN (`-g -`), `render -d`, live self-signed HTTPS strict rejection / `ca-file` / `allow-insecure` |
| Deterministic fuzz smoke | `tests/fuzz_smoke.rs` | 1 | Seeded mutation inputs exercising config loader, Go template engine, matcher/`gjson`, and all formatters without panics |
| Integration tests | `tests/integration_tests.rs` | 8 | Mock `SystemProvider` across all 15 executable resources (incl. upstream property-name quirks), `shouldSkip` cascade, recursive `gossfile` imports/globs/cycles/limits, retry loop & exit `3`, all 9 formatters + 5 options + exit codes, `add`/`autoadd` metadata preservation & `--exclude-attr`, live local TCP/HTTP/UDP-DNS fixtures, live `serve` 8-way concurrent singleflight + `Accept` negotiation + `/metrics` + TTL expiry + shutdown |
| Property-based tests (`proptest`) | `tests/property_tests.rs` | 7 | Duration round-trip & parser, DNS wire decoder, template engine, matcher/`gjson`/`semver`/`have-patterns`, config loader, XML/Prometheus escaping |
| Upstream golden fixtures | `tests/upstream_golden.rs` | 1 (16 files) | Byte-for-byte comparison against all 16 upstream `v0.4.10` `out_matching_*` files (`rspecish`, `documentation`, `tap`, `nagios` for passing/failing basic & transformer fixtures) |
| Doc-tests | `src/lib.rs` | 1 | Public library facade example |
| **Total Rust test cases** | | **52** | **0 failed, 0 ignored** |

Continuous `libFuzzer` harnesses are also provided in `fuzz/fuzz_targets/` (`fuzz_loader`, `fuzz_template`, `fuzz_matcher`, `fuzz_formatter`).

## 2. Differential Verification vs. Upstream Go `v0.4.10`

The differential harness ([tests/differential/diff_runner.py](../tests/differential/diff_runner.py)) executes both the verified upstream Go `v0.4.10` binary and `goss-rs` side by side on identical temporary fixtures, comparing exit codes, stdout, JSON structure, formatters, HTTP statuses, headers, and bodies. Only explicitly justified nondeterministic fields (such as execution durations and concurrent `nagios` verbose line ordering) are normalized — see [tests/differential/normalization.md](../tests/differential/normalization.md).

| Group | Linux `x86_64` | Windows `x86_64` | Notes |
| --- | ---: | ---: | --- |
| CLI `--version` / `-v` | 2 / 2 | 2 / 2 | Exact output match |
| Upstream golden fixtures × 9 formatters | 36 / 36 | 36 / 36 | `matching_basic`, `matching_basic_failing`, `matching_transformers`, `matching_transformers_failing` |
| End-to-end `validate`, `render`, JSON specs, stdin, env vars | 8 / 8 | 8 / 8 | Includes 4-space YAML single-quote parity |
| Native Linux system resources (`dpkg`, `user`, `group`, `port`, `process`, `kernel-param`, `mount`, `interface`) | 3 / 3 | — | Linux-only |
| Error paths & exit codes (`78`, `1`, `3`) | 11 / 11 | 11 / 11 | Missing file, 0 tests, unknown attr, null resource, missing template key, malformed YAML, unknown ext, import cycle, bad format, bad log-level, retry timeout |
| `add` / `autoadd` bidirectional round-trip | 4 / 4 | 2 / 2 | Oracle validates Rust-generated spec and Rust validates oracle-generated spec (`autoadd` added on Linux) |
| Live HTTP `serve` pass/fail × 5 `Accept` headers | 10 / 10 | 10 / 10 | Default, `application/json`, `application/vnd.goss-{tap,rspecish,prometheus}` |
| **Total differential cases** | **74 / 74** | **69 / 69** | **0 failures** |

## 3. Executed Verification Commands

### Local Host Runs

- `cargo fmt --all -- --check` — **PASS** (Windows & WSL2 Ubuntu 24.04)
- `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings` — **PASS** (Windows & WSL2 Ubuntu 24.04, 0 warnings)
- `cargo test --locked --workspace --all-features` — **PASS** (`52/52` on Windows & WSL2 Ubuntu 24.04)
- `cargo test --locked --workspace --doc` — **PASS** (`1/1` on Windows & WSL2 Ubuntu 24.04)
- `cargo build --locked --release --bin goss` (with `--remap-path-prefix`) — **PASS** for:
  - `x86_64-unknown-linux-gnu` (`5,403,888` B)
  - `x86_64-unknown-linux-musl` (`5,534,864` B, `static-pie linked`)
  - `aarch64-unknown-linux-musl` (`4,592,208` B, `statically linked`, verified live under `qemu-aarch64-static`)
  - `x86_64-pc-windows-gnu` (`4,733,952` B)
- Unix command timeout process-group kill (`-pgid`) — **PASS** (`sleep` background child confirmed terminated via `pgrep`)
- Shell wrappers syntax (`bash -n extras/{dgoss,dcgoss,kgoss}`) — **PASS** (LF line endings enforced via `.gitattributes`)
- `cargo audit` — **PASS** (`0` vulnerabilities; 2 unmaintained warnings documented in [SECURITY.md](SECURITY.md))
- Dependency license/source audit (`cargo metadata --locked`) — **PASS** (`229` crates, 100% `crates.io`, `0` wildcards, all SPDX licenses satisfy `deny.toml`)
- Binary path-leak scan — **PASS** (`0` local build paths or hostnames embedded)

### GitHub Actions CI (Run `47625239008` — 16/16 PASS)

Defined in [.github/workflows/ci.yml](../.github/workflows/ci.yml), all jobs passed on commit `06b3257`:
- **PASS** — Format & Clippy (`ubuntu-24.04`)
- **PASS** — Test + doc-test + release smoke on `ubuntu-24.04`, `macos-15` (`aarch64`), and `windows-2022` (`msvc`)
- **PASS** — MSRV `1.88.0` check (`cargo check --locked --workspace --all-targets --all-features`)
- **PASS** — Linux differential suite vs. pinned Goss `v0.4.10` (`74/74`)
- **PASS** — Static Linux `musl` builds (`x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`)
- **PASS** — 5-distro container runtime smoke with live `package` checks: `debian:bookworm-slim` (`dpkg`), `ubuntu:24.04` (`dpkg`), `alpine:3.21` (`apk` + live `dgoss run`), `rockylinux:9` (`rpm`), `archlinux:latest` (`pacman`)
- **PASS** — Security Audit & Licenses (`rustsec/audit-check` `0` vulnerabilities + `cargo deny check`)
- **PASS** — Multi-stage `Dockerfile` build & non-root `scratch` image smoke (`6,095,432` bytes / `5.81 MiB`, `USER 65532:65532`)

### Remaining Unverified External Scenarios

- Live `dcgoss` (Docker Compose multi-container) and `kgoss` (Kubernetes cluster with `kubectl`)
- Live non-systemd init daemons (OpenRC/SysV/Upstart running services inside full-init containers/VMs)
- Intel `x86_64` macOS runtime hardware (cross-compiled only)
- Continuous nightly `libFuzzer` runs (`cargo +nightly fuzz run`; deterministic mutation coverage runs via `tests/fuzz_smoke.rs`)
