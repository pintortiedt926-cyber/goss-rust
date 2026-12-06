# Compatibility Matrix

Reference upstream: **Goss `v0.4.10`** (commit `3ff92c1224f06c3ee08a17bd58f03948d798b392`).

Status legend:
- `pending` — not yet implemented
- `implemented` — implemented, awaiting runtime verification on the target environment
- `verified` — verified by unit, integration, and/or differential tests against upstream `v0.4.10`
- `partial` — core contract verified; specific sub-providers, optional functions, or external runtime integrations remain unverified or intentionally omitted
- `unsupported` — intentionally omitted or unavailable on the target platform

---

## 1. CLI Commands & Aliases

| Item | Upstream Behavior (`v0.4.10`) | Status | Test / Fixture | Known Difference |
| --- | --- | --- | --- | --- |
| `validate`, `v` | Validate system against gossfile (`-g -` supports stdin) | verified | `tests/differential/diff_runner.py`, `tests/cli_and_tls.rs` | — |
| `serve`, `s` | Serve HTTP health endpoint + `/metrics` | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | Adds singleflight mutex on stale cache & graceful shutdown |
| `render`, `r` | Render templates, vars, and recursive imports to YAML/JSON | verified | `tests/differential/diff_runner.py`, `tests/cli_and_tls.rs` | — |
| `add`, `a` | Add resource checks from live system state | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | Atomic temp-file write prevents corrupting target on failure |
| `autoadd`, `aa` | Auto-detect matching resources (+ process listening ports) | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` (Linux round-trip) | — |
| `help`, `h`, `-h`, `--help` | Print command help | verified | `tests/cli_and_tls.rs` | Minor help-text layout differences (`clap` vs `urfave/cli`) |
| `-v`, `--version` | Print `goss version <version>` | verified | `tests/cli_and_tls.rs`, `tests/differential/diff_runner.py` | Prints `goss version 0.4.10` matching upstream contract |
| Shell completion | `EnableShellCompletion: true` | verified | `tests/cli_and_tls.rs` | Subcommand `completion <shell>` (`bash`, `zsh`, `fish`, `powershell`, `elvish`) |

## 2. Global & Local Flags / Environment Variables

| Flag / Env | Default | Upstream Behavior | Status | Test / Fixture | Known Difference |
| --- | --- | --- | --- | --- | --- |
| `--log-level`, `--loglevel`, `-L`, `-l` / `GOSS_LOGLEVEL` | `INFO` | `TRACE`, `DEBUG`, `INFO`, `WARN`, `ERROR`; invalid exits `1` | verified | `src/logging.rs`, `tests/differential/diff_runner.py` | — |
| `--gossfile`, `-g` / `GOSS_FILE` | `./goss.yaml` | Spec path or `-` for stdin | verified | `tests/differential/diff_runner.py`, `tests/cli_and_tls.rs` | — |
| `--vars` / `GOSS_VARS` | `""` | YAML/JSON variable file | verified | `src/config/vars.rs`, `tests/differential/diff_runner.py` | — |
| `--vars-inline` / `GOSS_VARS_INLINE` | `""` | Inline YAML/JSON variables overriding `--vars` | verified | `src/config/vars.rs`, `tests/differential/diff_runner.py` | — |
| `--package` | auto | Explicit package manager (`apk`, `dpkg`, `pacman`, `rpm`) | verified | `src/platform/package.rs`, `tests/integration_tests.rs` | Missing binary returns validation error instead of false `installed: false` |
| `--use-alpha` / `GOSS_USE_ALPHA` (macOS/Windows) | `"0"` | Exits `1` with instructions unless set to `"1"` | verified | `tests/cli_and_tls.rs` (Windows) | macOS gate shares identical `cfg` path (CI-only verification) |
| `validate -f`, `--format` / `GOSS_FMT` | `rspecish` | Output format name | verified | `tests/differential/diff_runner.py` | — |
| `validate -o`, `--format-options` / `GOSS_FMT_OPTIONS` | `[]` | Repeatable / comma-separated options | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| `validate --color` / `GOSS_COLOR` | `false` | Force ANSI colors on | verified | `tests/integration_tests.rs` | — |
| `validate --no-color` / `GOSS_NOCOLOR` | `false` | Force ANSI colors off | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| `validate -s`, `--sleep` / `GOSS_SLEEP` | `1s` | Go duration between retries | verified | `tests/integration_tests.rs`, `src/duration.rs` | — |
| `validate -r`, `--retry-timeout` / `GOSS_RETRY_TIMEOUT` | `0` | Go duration timeout; exits `3` when `elapsed + sleep > timeout` | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| `validate --max-concurrent` / `GOSS_MAX_CONCURRENT` | `50` | Worker cap (`min(cpus*5, max)`) | verified | `tests/integration_tests.rs` | Non-positive values clamped to `1` |
| `serve -f`, `--format` / `GOSS_FMT` | `rspecish` | Default response format | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| `serve -o`, `--format-options` / `GOSS_FMT_OPTIONS` | `[]` | Formatter options | verified | `tests/integration_tests.rs` | — |
| `serve -c`, `--cache` / `GOSS_CACHE` | `5s` | Result cache TTL | verified | `tests/integration_tests.rs` | Singleflight mutex prevents stampede on cold/expired cache |
| `serve -l`, `--listen-addr` / `GOSS_LISTEN` | `:8080` | `[ip]:port` bind address | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| `serve -e`, `--endpoint` / `GOSS_ENDPOINT` | `/healthz` | Health endpoint path | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| `serve --max-concurrent` / `GOSS_MAX_CONCURRENT` | `50` | Validation concurrency cap | verified | `tests/integration_tests.rs` | — |
| `render -d`, `--debug` | `false` | Prints `DEBUG: file after text/template render` | verified | `tests/cli_and_tls.rs` | — |
| `add --exclude-attr` | `[]` | Glob patterns of attributes to omit | verified | `tests/integration_tests.rs` | Fixes upstream `group` typo (`"stderr"` -> `"gid"`) |
| `add addr --timeout` | `500ms` | Dial timeout | verified | `src/cli.rs`, `src/generate/mod.rs` | — |
| `add command --timeout` | `10s` | Execution timeout | verified | `src/cli.rs`, `src/generate/mod.rs` | — |
| `add dns --timeout`, `--server` | `500ms`, `""` | DNS timeout & server | verified | `src/cli.rs`, `src/generate/mod.rs` | — |
| `add http -k`, `-r`, `--timeout`, `-u`, `-p`, `-x` | `false`, `false`, `5s`, `""` | TLS insecure, no redirects, timeout, Basic Auth, proxy | verified | `src/cli.rs`, `src/generate/mod.rs` | — |
| `add mount --timeout` | `1000ms` | Mount query timeout | verified | `src/cli.rs`, `src/generate/mod.rs` | — |

## 3. Exit Codes

| Scenario | Upstream Exit Code | Status | Test / Fixture | Known Difference |
| --- | ---: | --- | --- | --- |
| All checks pass / skipped | `0` | verified | `tests/differential/diff_runner.py` | — |
| Failure (`rspecish`, `documentation`, `json`, `junit`, `tap`, `silent`) | `1` | verified | `tests/differential/diff_runner.py` | — |
| Failure (`nagios`) | `2` | verified | `tests/differential/diff_runner.py` | — |
| Failure (`prometheus`, `structured`) | `0` | verified | `tests/differential/diff_runner.py` | — |
| `validate --retry-timeout` reached | `3` | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| Config load / parse / template / 0-tests / cycle / unknown attr error | `78` | verified | `tests/differential/diff_runner.py` | — |
| Invalid `--log-level` or invalid `--format` | `1` | verified | `tests/differential/diff_runner.py` | — |
| Missing `--use-alpha=1` on Windows/macOS | `1` | verified | `tests/cli_and_tls.rs` (Windows) | — |

## 4. Config Loading, Merge & Imports

| Feature | Upstream Behavior | Status | Test / Fixture | Known Difference |
| --- | --- | --- | --- | --- |
| YAML (`.yaml`, `.yml`) & JSON (`.json`) | Selected by extension; stdin auto-detected (JSON then YAML) | verified | `tests/differential/diff_runner.py`, `tests/cli_and_tls.rs` | — |
| Unknown top-level keys | Ignored by `yaml.Unmarshal` / `json.Unmarshal` | verified | `tests/differential/diff_runner.py` | — |
| Unknown resource attributes | Rejected: `invalid Attribute for <Type>:<id>: <attr>` (exit 78) | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| Null resource body | Rejected: `Could not parse resource <Type>:<id>` (exit 78) | verified | `tests/differential/diff_runner.py` | — |
| Missing required matcher (`nil`) | Fails assertion with `Syntax Error: Missing required attribute` | verified | `src/resources/`, `tests/integration_tests.rs` | — |
| `title`, `meta`, `skip` | Preserved across resources and `add`/`autoadd` updates | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| Recursive `gossfile` imports | Relative paths resolved against importing file dir; glob sorted; keys sorted; later overwrites earlier with `[WARN]` | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | Bounded total files / glob matches / file size (see §10) |
| Import cycle / max depth | `depth >= 50` returns `max depth of 50 reached...` | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| `gossfile` `skip: true` | Skips glob expansion and reading | verified | `tests/integration_tests.rs` | — |
| `gossfile` `file:` override | Overrides map key path | verified | `tests/integration_tests.rs` | — |
| Unmatched glob | Error: `no matched files were found: "<path>"` | verified | `tests/integration_tests.rs` | — |
| 0 resources after merge | Error: `found 0 tests, source: <source>` (exit 78) | verified | `tests/differential/diff_runner.py` | — |

## 5. Resource Types & Properties

| Resource | Attributes (YAML/JSON) | Result Property Names | Status | Test / Fixture | Known Difference |
| --- | --- | --- | --- | --- | --- |
| `file` | `title`, `meta`, `path`, `exists`, `mode`, `size`, `owner`, `uid`, `group`, `gid`, `linked-to`, `filetype`, `contains` (deprecated), `contents`, `md5`, `sha256`, `sha512`, `skip` | `exists`, `mode`, `owner`, `uid`, `group`, `gid`, `linkedto`, `filetype`, `contains`, `contents`, `size`, `md5`, `sha256`, `sha512` | verified | `tests/integration_tests.rs`, Linux & Windows differential | Windows `mode`/`owner`/`group`=`"-1"`, `uid`/`gid`=`-1` matching upstream `file_windows.go` |
| `package` | `title`, `meta`, `name`, `installed`, `versions`, `skip` | `installed`, `version` | verified | `src/platform/package.rs`, Linux differential (`dpkg`), CI 5-distro smoke | All 4 package managers verified live: `dpkg` (Debian/Ubuntu), `apk` (Alpine 3.21), `rpm` (Rocky Linux 9), `pacman` (Arch Linux). Missing tool returns error instead of false `installed: false` |
| `service` | `title`, `meta`, `name`, `enabled`, `running`, `runlevels`, `skip` | `enabled`, `running`, `runlevels` | partial | `tests/integration_tests.rs`, `src/platform/service.rs` | `systemd`, `systemdlegacy`, `upstart`, `alpineinit` (OpenRC), `init` (SysV) implemented; mock-tested. Non-systemd init live runs pending container/VM fixtures |
| `port` | `title`, `meta`, `port`, `listening`, `ip`, `skip` | `listening`, `ip` | verified | `src/platform/port.rs`, Linux differential | Native `/proc/net/{tcp,tcp6,udp,udp6}` + `/proc/<pid>/fd` on Linux; unsupported error on Windows |
| `addr` | `title`, `meta`, `address`, `local-address`, `reachable`, `timeout` (500ms), `skip` | `reachable` | verified | `tests/integration_tests.rs` (live local TCP) | — |
| `user` | `title`, `meta`, `username`, `exists`, `uid`, `gid`, `groups`, `home`, `shell`, `skip` | `exists`, `uid`, `gid`, `groups`, `home`, `shell` | verified | `src/platform/user_group.rs`, Linux differential | Deprecated string-to-int warning for `uid`/`gid` without panicking |
| `group` | `title`, `meta`, `groupname`, `exists`, `gid`, `skip` | `exists`, `gid` | verified | `src/platform/user_group.rs`, Linux differential | `add group --exclude-attr gid` properly excludes `gid` (upstream had typo `"stderr"`) |
| `command` | `title`, `meta`, `exec`, `exit-status`, `stdout`, `stderr`, `timeout` (10000ms), `skip` | `exit-status`, `stdout`, `stderr` | verified | `tests/integration_tests.rs`, Linux & Windows differential | Kills child process group (`-pgid`) on Unix timeout (verified live); bounds captured stdout/stderr |
| `dns` | `title`, `meta`, `resolve`, `resolvable`, `resolveable` (legacy), `addrs`, `timeout` (500ms), `server`, `skip` | `resolvable`, `addrs` | verified | `src/platform/dns.rs`, `tests/integration_tests.rs` (live local UDP DNS), `tests/property_tests.rs` | Pure-Rust RFC 1035 wire client for `A`, `AAAA`, `PTR`, `CNAME`, `MX`, `NS`, `SRV`, `TXT`, `CAA`, default `A`+`AAAA`, 3 retries |
| `process` | `title`, `meta`, `comm`, `running`, `skip` | `running` | verified | `src/platform/process.rs`, Linux & Windows differential | Native `/proc/<pid>/stat` on Linux, Win32 Toolhelp32 snapshot on Windows |
| `kernel-param` | `title`, `meta`, `name`, `value`, `skip` | `value` | verified | `src/platform/kernel_param.rs`, Linux differential, `aarch64` QEMU smoke | Native `/proc/sys/` reader with path-traversal guard |
| `mount` | `title`, `meta`, `mountpoint`, `exists`, `opts`, `vfs-opts`, `source`, `filesystem`, `timeout` (1000ms), `usage`, `skip` | `exists`, `opts`, `vfs-opts`, `source`, `filesystem`, `usage` | verified | `src/platform/mount.rs`, Linux differential | Native `/proc/self/mountinfo` + `statfs` |
| `interface` | `title`, `meta`, `name`, `exists`, `addrs`, `mtu`, `skip` | `exists`, `addrs`, `mtu` | verified | `tests/integration_tests.rs`, Linux differential | Native `getifaddrs` + `/sys/class/net/<name>/mtu` |
| `http` | `title`, `meta`, `url`, `method`, `status`, `allow-insecure`, `no-follow-redirects`, `timeout` (5000ms), `request-headers`, `request-body`, `headers`, `body`, `username`, `password`, `ca-file`, `cert-file`, `key-file`, `proxy`, `skip` | `status`, `Headers`, `Body` | verified | `tests/integration_tests.rs`, `tests/cli_and_tls.rs` (live HTTPS strict/CA/insecure) | Uses `rustls` + `ring`; caps response body size; TLS verified by default |
| `gossfile` | `title`, `meta`, `file`, `skip` | (import only) | verified | `tests/integration_tests.rs`, `tests/differential/diff_runner.py` | — |
| `matching` | `title`, `meta`, `content`, `as-reader`, `matches`, `skip` | `matches` | verified | `tests/upstream_golden.rs` (16/16 byte-exact), differential | — |

## 6. Matcher Engine & Transformers

| Matcher / Transformer | Upstream Behavior | Status | Test / Fixture | Known Difference |
| --- | --- | --- | --- | --- |
| Default scalar string | `ToString` + `Equal` | verified | `matching_basic`, `matching_transformers` | — |
| Default scalar number | `ToNumeric` + `BeNumerically("eq")` | verified | `matching_basic`, `matching_transformers` | — |
| Default scalar bool | `Equal` | verified | `matching_basic` | — |
| Default array | `ContainElements` (or `HavePatterns` on reader) | verified | `matching_basic` | — |
| `equal` | Deep structural equality | verified | `matching_basic` | — |
| `have-prefix` / `have-suffix` | `ToString` + prefix/suffix | verified | `matching_basic` | — |
| `contain-substring` | `ToString` + substring | verified | `matching_basic` | — |
| `match-regexp` | `ToString` + RE2 regex match | verified | `matching_basic` | Rust `regex` (linear-time, RE2-compatible syntax; no backreferences) |
| `have-len` | Length of string (bytes), array, or map | verified | `matching_basic` | — |
| `have-patterns` | Line-oriented scanner (`/` regex, `!` inverse, `\` escape, 1 MiB line limit) | verified | `src/matcher/patterns.rs`, `matching_basic` | — |
| `have-key` | Map key matches sub-matcher | verified | `matching_transformers` | — |
| `contain-element` | `ToArray` + at least one element matches | verified | `matching_basic` | — |
| `contain-elements` | `ToArray` + injective bipartite match of sub-matchers (tracks missing/found) | verified | `src/matcher/collections.rs`, `matching_basic` | — |
| `consist-of` | Exact bijective match of elements (tracks missing/extra/found) | verified | `src/matcher/collections.rs`, `matching_basic` | — |
| `and` / `or` / `not` | Short-circuit logical combinators with upstream failure messages | verified | `matching_basic` | — |
| `gt` / `ge` / `lt` / `le` | `ToNumeric` + numeric comparison | verified | `matching_transformers` | — |
| `semver-constraint` | `blang/semver/v4` range on single version or non-empty list | verified | `src/matcher/semver.rs`, `matching_basic` | — |
| `gjson` | `tidwall/gjson` path transformer(s) combined with `and` | verified | `src/matcher/gjson.rs`, `matching_transformers` | — |
| `WithSafeTransform` (`untransformed-value`) | Preserves `untransformed-value` and inner failure stub on transform error | verified | `tests/differential/diff_runner.py` (`json`/`structured`) | — |
| Unified diff on string failures | Non-compact `--- test` / `+++ actual` context=1 diff | verified | `src/matcher/diff.rs`, `matching_basic_failing` | — |

## 7. Go `text/template`, Goss Functions & Sprig v3

| Feature | Upstream Behavior | Status | Test / Fixture | Known Difference |
| --- | --- | --- | --- | --- |
| Grammar: `{{ ... }}`, `{{-`, `-}}`, `{{/* ... */}}` | Go `text/template` | verified | `src/template/`, `tests/differential/diff_runner.py` | — |
| Context: `.`, `$`, `.Vars`, `.Env`, field/map chaining | `missingkey=error` on field access; `index` returns zero value | verified | `src/template/`, `tests/differential/diff_runner.py` | — |
| Variables: `$x := expr`, `$x = expr` | Scoped reassignment | verified | `src/template/` | — |
| Control: `if`/`else if`/`else`/`end`, `with`/`else with`, `range` (`break`/`continue`/`else`), `define`/`template`/`block` | Go `text/template` | verified | `src/template/`, `tests/differential/diff_runner.py` | — |
| Builtins: `and`, `or`, `not`, `eq`, `ne`, `lt`, `le`, `gt`, `ge`, `index`, `slice`, `len`, `print`, `printf`, `println`, `html`, `js`, `urlquery`, `call` | Go `text/template` (short-circuit `and`/`or`) | verified | `src/template/`, `tests/differential/diff_runner.py` | — |
| Goss funcs: `mkSlice`, `readFile`, `getEnv`, `regexMatch`, `toUpper`, `toLower`, `findStringSubmatch` | Exact `template.go` semantics (overrides Sprig) | verified | `src/template/`, `tests/differential/diff_runner.py` | `findStringSubmatch` returns error instead of panicking on bad regex |
| Sprig v3 core funcs | Strings, string slices, math/float math, default/empty/coalesce/ternary/fail, encoding (`b64enc`/`b64dec`/`toJson`/`toPrettyJson`/`toRawJson`/`fromJson`), list/dict, path, regex, crypto (`sha256sum`/`sha512sum`/`md5sum`), semver, type conversion, date, `env`/`expandenv` | partial | `src/template/`, `tests/differential/diff_runner.py` | 100+ core functions supported; cryptographic keygen (`genCA`, `genSelfSignedCert`, `derivePassword`) and live DNS lookup (`getHostByName`) are omitted |

## 8. Output Formatters & HTTP `serve`

| Formatter / Feature | Upstream Behavior | Status | Test / Fixture | Known Difference |
| --- | --- | --- | --- | --- |
| `rspecish` | `.`/`F`/`S` + `Failures/Skipped` + summary, exit 0/1 | verified | `tests/upstream_golden.rs`, differential | — |
| `documentation` | Full per-result lines + `Failures/Skipped` + summary, exit 0/1 | verified | `tests/upstream_golden.rs`, differential | — |
| `json` | `results` + `summary` (`successful = result != FAIL`), 4-space `pretty`, exit 0/1 | verified | `tests/differential/diff_runner.py` | — |
| `structured` | `results` + `summary` + `summary-line`, 2-space `pretty`, always exit `0` | verified | `tests/differential/diff_runner.py` | — |
| `junit` | XML `<testsuite>` / `<testcase>` / `<failure>` / `<skipped/>`, exit 0/1 | verified | `tests/differential/diff_runner.py` | — |
| `nagios` | `GOSS OK` / `GOSS CRITICAL`, `perfdata`, `verbose`, exit 0/**2** | verified | `tests/upstream_golden.rs`, differential | — |
| `prometheus` | `goss_tests_*` counters in 0.0.4 text format, `verbose` adds `resource_id`, always exit `0` | verified | `tests/integration_tests.rs`, differential | Multi-resource `run_outcomes_total` fix (see §10.8) |
| `tap` | `1..N`, `ok`/`not ok`/`# SKIP`, exit 0/1 | verified | `tests/upstream_golden.rs`, differential | — |
| `silent` | Empty stdout, exit 0/1 | verified | `tests/differential/diff_runner.py` | — |
| Format options | `sort`, `pretty`, `perfdata`, `verbose`, `exclude_raw` | verified | `tests/integration_tests.rs`, differential | — |
| `serve` health endpoint | Default `:8080/healthz`, `200`/`503`, TTL cache | verified | `tests/integration_tests.rs`, differential | Adds singleflight locking & graceful shutdown |
| `serve` `Accept` negotiation | `application/vnd.goss-<fmt>`, `application/json`, `text/json` | verified | `tests/integration_tests.rs`, differential | — |
| `serve` `Content-Type` | `application/json`, `text/plain; version=0.0.4`, `application/vnd.goss-<fmt>` | verified | `tests/integration_tests.rs`, differential | — |
| `serve` `/metrics` | Prometheus metrics endpoint | verified | `tests/integration_tests.rs` | Exposes `goss_rs_*` process/server metrics instead of Go runtime `go_*` metrics |

## 9. Platforms & Container Integrations

| Target / Integration | Upstream Status | Port Status | Verification Environment | Notes |
| --- | --- | --- | --- | --- |
| Linux `x86_64` (GNU) | Primary | verified | WSL2 Ubuntu 24.04 | Full test suite + 74/74 differential oracle + stripped release build |
| Linux `x86_64` (musl, static) | Primary | verified | WSL2 Ubuntu 24.04 | `static-pie linked`, 74/74 differential oracle + process-group timeout test |
| Linux `aarch64` (musl, static) | Supported | verified | Cross-built on Linux + `qemu-aarch64-static` | `statically linked`, live `--version` and 7-assertion validation verified under QEMU |
| Windows `x86_64` (alpha flag) | Alpha | verified | Windows host (`gnu`) + CI `windows-2022` (`msvc`) | `52` Rust tests + release smoke in CI + `69/69` local differential oracle |
| macOS `aarch64` (alpha flag) | Alpha | verified | GitHub Actions `macos-15` | `52` Rust tests + doc-test + release smoke check passed in CI |
| macOS `x86_64` (alpha flag) | Alpha | implemented | Cross-compiled in Release workflow | Built on `macos-15`; not executed on Intel macOS hardware |
| Multi-distro matrix (Debian/Ubuntu/Alpine/Rocky/Arch) | Supported | verified | GitHub Actions Docker smoke matrix | Live static musl execution + `package` checks passed on `debian:bookworm-slim`, `ubuntu:24.04`, `alpine:3.21`, `rockylinux:9`, `archlinux:latest` |
| `extras/dgoss` | Shell wrapper | verified | `bash -n` + live CI `dgoss run alpine:3.21` | Verbatim upstream `v0.4.10` (LF-normalized, `0755`); verified live with `GOSS_PATH` in CI |
| `extras/dcgoss` | Shell wrapper | partial | `bash -n` + dry invocation check | Verbatim upstream `v0.4.10` (LF-normalized, `0755`); live Compose run requires multi-container fixture |
| `extras/kgoss` | Shell wrapper | partial | `bash -n` + `GOSS_PATH` resolution check | Verbatim upstream `v0.4.10` (LF-normalized, `0755`); live K8s run requires `kubectl` + cluster |
| Multi-stage `Dockerfile` | Scratch/minimal | verified | GitHub Actions `Container Image Smoke` | `docker build` + `docker run --rm --version` passed (`6,095,432` bytes / `5.81 MiB`, `USER 65532:65532`) |

## 10. Intended Security and Safety Differences

1. **No panics on invalid user input**:
   - `findStringSubmatch` returns a template error on invalid regex instead of calling `regexp.MustCompile` (which panics in upstream `template.go:82`).
   - `deprecateAtoI` returns a validation error on non-integer strings instead of panicking (`resource/resource.go:62`).
   - `kernel-param` rejects keys containing `/`, `\`, NUL, `.`, or `..` traversal outside `/proc/sys/`.
   - `add` HTTP request headers lacking `:` / `: ` return an error instead of slicing out of bounds (`system/http.go:1085`).
2. **Resource limits (`SafetyLimits`)**:
   - Spec / vars / stdin / `readFile` size cap: 16 MiB (default).
   - Maximum imported gossfiles per run: 1,024; maximum glob matches per pattern: 1,024; import depth limit: 50 (same as upstream).
   - Template loop iteration cap: 1,000,000 iterations; template recursion depth: 64.
   - YAML deserialization alias expansion cap (256) enforced against billion-laughs payloads.
   - Command captured `stdout`/`stderr` cap: 32 MiB per stream; HTTP response body cap: 64 MiB.
   - Timed-out `command` kills the child process group (`SIGKILL` to `-pgid` on Unix; terminate on Windows) instead of leaving orphan background processes running.
3. **Health server cache stampede protection**:
   - Concurrent requests hitting a cold or expired cache coordinate via a `tokio::sync::Mutex` singleflight lock (`serve.go` declared `gossMu` in upstream without locking it) and support graceful shutdown.
4. **Atomic writes for `add` / `autoadd`**:
   - Writes to a sibling temporary file, calls `sync_all()`, and atomically renames into place (with backup/restore on Windows) so I/O failures never truncate an existing gossfile.
5. **Bug fix in `add group --exclude-attr gid`**:
   - Upstream `resource/group.go:73` checked `contains(config.IgnoreList, "stderr")`; `goss-rs` checks `"gid"`.
6. **Strict TLS by default**:
   - TLS certificate verification is always enabled unless `allow-insecure: true` (or `add http -k/--insecure`) is explicitly specified.
7. **Reproducible release path remapping**:
   - Release builds remap workspace, Cargo home, and rustup paths via `--remap-path-prefix` and strip symbols so local build paths are excluded from binaries.
8. **Prometheus multi-resource `run_outcomes_total` fix**:
   - `goss-rs` tracks `seen_any` across all resource groups instead of resetting `overall_outcome` on each resource group's first result (`i == 0`), preventing a later passing/skipped resource group from masking an earlier failure.
9. **Explicit errors on missing tools / unsupported OS resources**:
   - When no supported package manager binary exists in `PATH`, or a Linux-only resource is invoked on an unsupported OS, `goss-rs` reports a validation error rather than returning a misleading `PASS` or `installed: false`.
