# Security & Operational Model

## Trust Boundary

**Goss specification files (`goss.yaml` / `goss.json`) and template variables (`--vars`, `--vars-inline`) are trusted inputs.**

- The `command` resource intentionally executes configured shell command strings (`sh -c <exec>` on Unix, `cmd /c <exec>` on Windows).
- The Go template layer exposes `readFile`, `getEnv`, `env`, `expandenv`, and `.Env`.
- Do **not** run `goss validate`, `goss render`, or `goss serve` on untrusted or externally supplied specifications.
- `goss serve` only evaluates a locally loaded specification fixed at startup; there is no remote endpoint to upload, modify, or execute arbitrary specs.

## Process Isolation & Subprocess Safety

- Only `command` invokes a shell (`sh -c` / `cmd /c`), preserving upstream Goss semantics.
- All other external utilities (`dpkg-query`, `rpm`, `apk`, `pacman`, `systemctl`, `service`, `getent`) are invoked via direct `execve` / `CreateProcess` with separated argument arrays — never interpolated through a shell.
- On Unix, subprocesses start in their own process group (`setpgid(0, 0)`). When a `command` times out, the entire process group receives `SIGKILL` to prevent orphaned background processes.
- `stdout` and `stderr` are drained concurrently up to a hard cap (`32 MiB` per stream by default) to prevent pipe deadlocks and unbounded memory growth.
- `kernel-param` keys are validated to forbid `/`, `\`, NUL bytes, `.`, and `..` path traversal outside `/proc/sys/`.
- `service` names containing `/` or `..` are rejected.

## Resource & Parser Limits (`SafetyLimits`)

| Limit | Default | Purpose |
| --- | ---: | --- |
| `max_config_file_bytes` | 16 MiB | Caps gossfile, vars file, stdin, and `readFile` reads |
| `max_import_depth` | 50 | Matches upstream recursive `gossfile` depth / cycle guard |
| `max_total_imports` | 1,024 | Prevents fan-out import exhaustion |
| `max_glob_matches` | 1,024 | Bounds per-pattern `gossfile` glob expansion |
| `max_yaml_aliases` | 256 | Mitigates YAML alias-expansion ("billion laughs") payloads |
| `max_template_iterations` | 1,000,000 | Prevents runaway `range` loops in templates |
| `max_template_depth` | 64 | Prevents infinite recursive `template`/`block` calls |
| `max_command_output_bytes` | 32 MiB | Bounds captured `stdout`/`stderr` per subprocess |
| `max_http_body_bytes` | 64 MiB | Bounds HTTP response body buffered in memory |
| `max_scan_line_bytes` | 1 MiB | Matches upstream `have-patterns` line scanner cap |
| `system_command_timeout_ms` | 30 s | Prevents hung package/service manager queries |

## TLS & Network Policy

- Strict TLS certificate validation is **enabled by default** (`rustls` + `ring`, system root store + `webpki-roots`).
- Custom private CAs are supported explicitly via `ca-file`, and mutual TLS via `cert-file` + `key-file`.
- Disabling verification requires explicit opt-in (`allow-insecure: true` in the spec or `-k`/`--insecure` for `goss add http`).
- `goss` initiates zero background telemetry, update checks, or network traffic outside explicitly configured `addr`, `dns`, and `http` resources.

## Sensitive Data & Health Endpoint Exposure

- Detailed output formats (`documentation`, `json`, `structured`, `junit`, `tap`, `rspecish` failure diffs, `nagios -o verbose`) can include failing file contents, command outputs, HTTP bodies, or URLs as required by the Goss output contract.
- Use `-o exclude_raw` to omit untransformed raw values from transformer failure chains.
- For externally reachable health probes (`goss serve`), bind to a private/loopback interface (`-l 127.0.0.1:8080`) or place behind an authenticated proxy, and prefer `-f silent` when callers only require HTTP `200`/`503` status codes.
- Note that `goss serve` honours `Accept: application/vnd.goss-<format>` content negotiation per the upstream contract; do not expose the endpoint directly to untrusted networks if specs check sensitive resources.
- `goss serve` guards cache refills with a singleflight lock so concurrent requests cannot trigger unbounded simultaneous validation runs.
- `goss` never modifies system state during `validate` or `serve` (aside from commands explicitly defined in a trusted spec) and never elevates privileges automatically.

## Safe Writes (`add` / `autoadd`)

- `goss add` and `goss autoadd` write to a temporary sibling file, call `sync_all()`, and atomically rename into place so write failures do not truncate or corrupt an existing `goss.yaml`.
- Empty configurations are never written to disk (matching upstream behavior).

## Reproducible & Sanitized Release Builds

- Release builds pass `--remap-path-prefix` for both workspace and Cargo home paths and `strip = true`, preventing local filesystem paths and symbols from leaking into distributed binaries.
- Static musl binaries run as non-root (`USER 65532:65532`) in the provided `scratch` container image.

## Known Unmaintained Dependency Warnings

`cargo audit` reports **0 known vulnerabilities** (`time` is pinned to `0.3.55`, resolving `RUSTSEC-2026-0009`, and `rustls-pemfile` was removed in favour of `rustls::pki_types::pem::PemObject`). Two transitive/direct `unmaintained` informational advisories remain without a drop-in upstream replacement:

| Crate | Advisory | Reason retained |
| --- | --- | --- |
| `chrono 0.4.45` | `RUSTSEC-2026-0543` | Used for RFC3339 logging timestamps and Sprig date/time template functions; monitor future migration to `jiff` |
| `unsafe-libyaml 0.2.11` | `RUSTSEC-2024-0449` | Transitive dependency of `serde_yaml_ng 0.10` providing YAML 1.1/1.2 parity with upstream `gopkg.in/yaml.v3`; guarded by `SafetyLimits` (16 MiB file cap and 256 YAML alias expansion cap) |

## Pre-Publication Checklist

Before any `git commit`, `push`, or release archive upload:

1. Review `git status` and `git diff --cached` for unintended files, secrets, tokens, private keys, or local paths.
2. Run `cargo audit` and `cargo deny check`.
3. Scan built release binaries for absolute build paths or sensitive host strings.
4. Verify SHA-256 checksums (`SHA256SUMS`) and SBOM/license bundle inside `artifacts/<version>/`.
