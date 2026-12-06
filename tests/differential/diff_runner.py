#!/usr/bin/env python3
"""Differential test harness comparing goss-rs against pinned upstream Goss v0.4.10."""

import argparse
import difflib
import http.server
import json
import os
import platform
import re
import shutil
import socket
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path

DUR_RE = re.compile(r"\d+\.\d{3}s")
JUNIT_TIME_RE = re.compile(r'time="\d+\.\d{3}"')
JUNIT_TS_RE = re.compile(r'timestamp="[^"]+"')
PROM_DUR_RE = re.compile(
    r"^(goss_tests_(?:outcomes|run)_duration_milliseconds\{[^}]*\}) [0-9.eE+-]+$",
    re.MULTILINE,
)
TRAIL_WS_RE = re.compile(r" +\n")


def norm_text(s: str) -> str:
    s = s.replace("\r\n", "\n")
    s = JUNIT_TIME_RE.sub('time="<DUR>"', s)
    s = JUNIT_TS_RE.sub('timestamp="<TS>"', s)
    s = DUR_RE.sub("<DUR>", s)
    s = PROM_DUR_RE.sub(r"\1 <MS>", s)
    s = TRAIL_WS_RE.sub("\n", s)
    return s


def norm_json_obj(obj):
    if not isinstance(obj, dict):
        return obj
    out = json.loads(json.dumps(obj))
    if isinstance(out.get("summary"), dict):
        out["summary"]["total-duration"] = 0
        if "summary-line" in out["summary"]:
            out["summary"]["summary-line"] = DUR_RE.sub(
                "<DUR>", out["summary"]["summary-line"]
            )
    if "summary-line" in out and isinstance(out["summary-line"], str):
        out["summary-line"] = DUR_RE.sub("<DUR>", out["summary-line"])
    if isinstance(out.get("results"), list):
        for r in out["results"]:
            r["duration"] = 0
            r["start-time"] = "<TS>"
            r["end-time"] = "<TS>"
            if isinstance(r.get("err"), str) and r["err"]:
                # Preserve exact presence of error; wording checked separately if exact.
                pass
    return out


def run_bin(binary: str, args: list[str], env: dict[str, str], stdin_data: bytes | None = None, cwd: str | None = None):
    proc = subprocess.run(
        [binary, *args],
        input=stdin_data,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=env,
        cwd=cwd,
        timeout=30,
    )
    return proc.returncode, proc.stdout.decode("utf-8", "replace"), proc.stderr.decode("utf-8", "replace")


class QuietHandler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/redirect":
            self.send_response(302)
            self.send_header("Location", "/ok")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if self.path == "/auth":
            if self.headers.get("Authorization") == "Basic dXNlcjpzZWNyZXQ=":
                body = b"authed"
                self.send_response(200)
            else:
                body = b"denied"
                self.send_response(401)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        ua = self.headers.get("User-Agent", "")
        host = self.headers.get("Host", "")
        body = json.dumps({"ok": True, "ua": ua, "host": host}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("X-Oracle", "yes")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):
        pass


def start_mock_dns():
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.bind(("127.0.0.1", 0))
    sock.settimeout(0.1)
    port = sock.getsockname()[1]
    stop_evt = threading.Event()

    def serve():
        while not stop_evt.is_set():
            try:
                data, peer = sock.recvfrom(512)
            except socket.timeout:
                continue
            except OSError:
                break
            if len(data) < 17:
                continue
            p = 12
            while p < len(data) and data[p] != 0:
                p += 1 + data[p]
            if p + 5 > len(data):
                continue
            qtype = int.from_bytes(data[p + 1 : p + 3], "big")
            q_end = p + 5
            rdata = None
            if qtype == 1:
                rdata = bytes([192, 0, 2, 77])
            elif qtype == 16:
                msg = b"oracle-txt"
                rdata = bytes([len(msg)]) + msg
            elif qtype == 15:
                rdata = bytes([0, 10]) + b"\x04mail\x07example\x00"
            header = bytearray(data[0:2]) + bytearray(b"\x81\x80\x00\x01")
            if rdata is not None:
                header += b"\x00\x01\x00\x00\x00\x00"
                pkt = (
                    bytes(header)
                    + data[12:q_end]
                    + b"\xc0\x0c"
                    + qtype.to_bytes(2, "big")
                    + b"\x00\x01\x00\x00\x00\x3c"
                    + len(rdata).to_bytes(2, "big")
                    + rdata
                )
            else:
                header += b"\x00\x00\x00\x00\x00\x00"
                pkt = bytes(header) + data[12:q_end]
            sock.sendto(pkt, peer)
        sock.close()

    t = threading.Thread(target=serve, daemon=True)
    t.start()
    return port, stop_evt


def find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--oracle", required=True, help="Path to upstream Go goss binary")
    parser.add_argument("--candidate", required=True, help="Path to Rust goss binary")
    parser.add_argument("--fixtures", required=True, help="Path to tests/fixtures/upstream")
    parser.add_argument("--report-json", help="Optional path to write JSON summary")
    args = parser.parse_args()

    oracle = str(Path(args.oracle).resolve())
    candidate = str(Path(args.candidate).resolve())
    assert oracle != candidate, "oracle and candidate must be distinct binaries"

    is_linux = platform.system() == "Linux"
    base_env = os.environ.copy()
    base_env["GOSS_USE_ALPHA"] = "1"
    base_env["GOSS_TEST_VAR"] = "env_ok"
    base_env["NO_COLOR"] = "1"

    # Start local HTTP & DNS fixtures
    httpd = socketserver.TCPServer(("127.0.0.1", 0), QuietHandler)
    http_port = httpd.server_address[1]
    http_thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    http_thread.start()
    dns_port, dns_stop = start_mock_dns()

    tmpdir = Path(tempfile.mkdtemp(prefix="goss_diff_"))
    results = []

    def record(name: str, passed: bool, detail: str = ""):
        status = "PASS" if passed else "FAIL"
        print(f"[{status}] {name}" + (f" -- {detail}" if detail and not passed else ""))
        results.append({"name": name, "passed": passed, "detail": detail})

    def compare_text(name: str, cli_args: list[str], mode: str = "exact", env_extra=None, stdin_data=None):
        env = base_env.copy()
        if env_extra:
            env.update(env_extra)
        oc, oo, oe = run_bin(oracle, cli_args, env, stdin_data=stdin_data)
        cc, co, ce = run_bin(candidate, cli_args, env, stdin_data=stdin_data)
        if oc != cc:
            record(name, False, f"exit code oracle={oc} candidate={cc}\noracle_out={oo[:200]}\ncand_out={co[:200]}\noracle_err={oe[:200]}\ncand_err={ce[:200]}")
            return
        if mode == "exit_only":
            record(name, True)
            return
        if mode == "json":
            try:
                oj = norm_json_obj(json.loads(oo))
                cj = norm_json_obj(json.loads(co))
            except Exception as exc:
                record(name, False, f"invalid JSON: {exc}\noracle={oo[:200]}\ncand={co[:200]}")
                return
            if oj != cj:
                diff = "".join(
                    difflib.unified_diff(
                        json.dumps(oj, indent=2, sort_keys=True).splitlines(True),
                        json.dumps(cj, indent=2, sort_keys=True).splitlines(True),
                        "oracle",
                        "candidate",
                    )
                )
                record(name, False, diff[:1200])
            else:
                record(name, True)
            return
        if mode == "nagios_verbose":
            olines = norm_text(oo).splitlines()
            clines = norm_text(co).splitlines()
            if olines[:1] != clines[:1] or sorted(re.sub(r"^Fail \d+ - ", "", l) for l in olines[1:]) != sorted(re.sub(r"^Fail \d+ - ", "", l) for l in clines[1:]):
                record(name, False, f"nagios verbose mismatch:\noracle={olines[:3]}\ncand={clines[:3]}")
            else:
                record(name, True)
            return
        no = norm_text(oo)
        nc = norm_text(co)
        if no != nc:
            diff = "".join(
                difflib.unified_diff(
                    no.splitlines(True), nc.splitlines(True), "oracle", "candidate"
                )
            )
            record(name, False, diff[:1200])
        else:
            record(name, True)

    try:
        # 1. Version
        compare_text("cli/version_long", ["--version"])
        compare_text("cli/version_short", ["-v"])

        # 2. All upstream matcher fixtures x all 9 formatters
        fx = Path(args.fixtures)
        for spec_name in [
            "matching_basic.yaml",
            "matching_basic_failing.yaml",
            "matching_transformers.yaml",
            "matching_transformers_failing.yaml",
        ]:
            sp = str(fx / spec_name)
            for fmt in [
                "rspecish",
                "documentation",
                "tap",
                "nagios",
                "junit",
                "silent",
                "prometheus",
            ]:
                opts = ["sort", "pretty"]
                cmp_mode = "exact"
                if fmt == "nagios":
                    opts = ["sort", "perfdata", "verbose"]
                    cmp_mode = "nagios_verbose"
                elif fmt == "prometheus":
                    opts = ["verbose"]
                compare_text(
                    f"golden/{spec_name}/{fmt}",
                    ["-g", sp, "v", "-f", fmt, "-o", ",".join(opts), "--no-color"],
                    mode=cmp_mode,
                )
            for fmt in ["json", "structured"]:
                compare_text(
                    f"golden/{spec_name}/{fmt}",
                    ["-g", sp, "v", "-f", fmt, "-o", "sort,pretty", "--no-color"],
                    mode="json",
                )

        # 3. Synthetic file + template + vars + vars-inline + recursive imports
        sample_file = tmpdir / "sample.txt"
        sample_file.write_text("alpha line\nbeta 123\ngamma end\n", encoding="utf-8")
        if is_linux:
            os.chmod(sample_file, 0o640)
        sample_link = tmpdir / "sample_link"
        if is_linux:
            os.symlink(str(sample_file), sample_link)

        vars_file = tmpdir / "vars.yaml"
        vars_file.write_text(
            "greeting: hello\noverride_me: from_file\nitems:\n  - one\n  - two\n",
            encoding="utf-8",
        )
        sub_dir = tmpdir / "sub"
        sub_dir.mkdir()
        (sub_dir / "inc1.yaml").write_text(
            'matching:\n'
            '  merged:\n'
            '    content: from_inc1\n'
            '    matches: from_inc1\n'
            '  tmpl_var:\n'
            '    content: \'{{ .Vars.greeting }}-{{ .Vars.override_me }}-{{ getEnv "GOSS_TEST_VAR" }}-{{ getEnv "UNSET_XYZ" "def" }}\'\n'
            '    matches: "hello-from_inline-env_ok-def"\n'
            '  tmpl_sprig:\n'
            '    content: \'{{ .Vars.items | join "," | upper }}-{{ add 10 5 }}-{{ "hi" | b64enc }}\'\n'
            '    matches: "ONE,TWO-15-aGk="\n'
            '  tmpl_regex:\n'
            '    content: \'{{ $m := findStringSubmatch "(?P<k>[a-z]+)=(?P<v>[0-9]+)" "port=9090" }}{{ get $m "k" }}:{{ get $m "v" }}\'\n'
            '    matches: "port:9090"\n',
            encoding="utf-8",
        )
        (sub_dir / "inc2.yaml").write_text(
            "matching:\n  merged:\n    content: from_inc2\n    matches: from_inc2\n",
            encoding="utf-8",
        )
        sample_path_yaml = str(sample_file).replace("\\", "/")
        root_spec = tmpdir / "root.yaml"
        root_spec.write_text(
            f"""
unknown_top_level_key: ignored
file:
  "{sample_path_yaml}":
    title: Sample File
    meta:
      role: fixture
    exists: true
    size: {sample_file.stat().st_size}
    filetype: file
    contents:
      - alpha line
      - "/^beta [0-9]+$/"
      - "!missing"
    md5: 5762e1e0f25df41a7e17f9a44577952f
command:
  echo-test:
    exec: echo hello_diff
    exit-status: 0
    stdout:
      - hello_diff
    stderr: []
    timeout: 5000
addr:
  "tcp://127.0.0.1:{http_port}":
    reachable: true
    timeout: 1000
  "tcp://127.0.0.1:1":
    reachable: false
    timeout: 200
http:
  "http://127.0.0.1:{http_port}/ok":
    status: 200
    headers:
      - "Content-Type: application/json"
      - "X-Oracle: yes"
    body:
      gjson:
        ok: true
        ua: "goss/0.4.10"
  "http://127.0.0.1:{http_port}/redirect":
    status: 302
    no-follow-redirects: true
  auth-ok:
    url: "http://127.0.0.1:{http_port}/auth"
    username: user
    password: secret
    status: 200
    body: [authed]
  auth-fail:
    url: "http://127.0.0.1:{http_port}/auth"
    username: user
    password: bad
    status: 401
dns:
  "A:test.local":
    resolvable: true
    server: "127.0.0.1:{dns_port}"
    timeout: 1000
    addrs: ["192.0.2.77"]
  "TXT:test.local":
    resolvable: true
    server: "127.0.0.1:{dns_port}"
    timeout: 1000
    addrs: ["oracle-txt"]
  "MX:test.local":
    resolvable: true
    server: "127.0.0.1:{dns_port}"
    timeout: 1000
    addrs: ["10 mail.example."]
  "AAAA:test.local":
    resolvable: false
    server: "127.0.0.1:{dns_port}"
    timeout: 500
matching:
  merged:
    content: from_root
    matches: from_root
  skipped_check:
    content: a
    matches: b
    skip: true
gossfile:
  "sub/*.yaml": {{}}
  skip_missing:
    file: "nonexistent.yaml"
    skip: true
""",
            encoding="utf-8",
        )
        # Update actual md5 dynamically
        import hashlib
        real_md5 = hashlib.md5(sample_file.read_bytes()).hexdigest()
        real_sha256 = hashlib.sha256(sample_file.read_bytes()).hexdigest()
        real_sha512 = hashlib.sha512(sample_file.read_bytes()).hexdigest()
        root_spec.write_text(
            root_spec.read_text(encoding="utf-8").replace(
                "md5: 5762e1e0f25df41a7e17f9a44577952f",
                f"md5: {real_md5}\n    sha256: {real_sha256}\n    sha512: {real_sha512}",
            ),
            encoding="utf-8",
        )

        var_args = [
            "--vars",
            str(vars_file),
            "--vars-inline",
            '{"override_me":"from_inline"}',
            "-g",
            str(root_spec),
        ]
        compare_text("e2e/validate_json", [*var_args, "v", "-f", "json", "-o", "sort"], mode="json")
        compare_text("e2e/validate_doc", [*var_args, "v", "-f", "documentation", "-o", "sort", "--no-color"])
        compare_text("e2e/validate_tap", [*var_args, "v", "-f", "tap", "-o", "sort", "--no-color"])
        compare_text("e2e/render_yaml", [*var_args, "render"])

        # JSON spec & render
        json_spec = tmpdir / "spec.json"
        json_spec.write_text(
            json.dumps({"matching": {"j1": {"content": "hello", "matches": {"have-prefix": "he"}}}}),
            encoding="utf-8",
        )
        compare_text("e2e/json_spec_validate", ["-g", str(json_spec), "v", "-f", "rspecish", "--no-color"])
        compare_text("e2e/json_spec_render", ["-g", str(json_spec), "render"])

        # STDIN validation
        stdin_yaml = b"matching:\n  from_stdin:\n    content: 99\n    matches:\n      gt: 50\n"
        compare_text("e2e/stdin_yaml", ["-g", "-", "v", "-f", "tap", "--no-color"], stdin_data=stdin_yaml)

        # Env var overrides (GOSS_FILE, GOSS_VARS, GOSS_VARS_INLINE, GOSS_FMT)
        compare_text(
            "e2e/env_vars",
            ["validate", "-o", "sort", "--no-color"],
            env_extra={
                "GOSS_FILE": str(json_spec),
                "GOSS_FMT": "nagios",
            },
        )

        # 4. Linux-native resources (file mode/owner/uid/group/gid/symlink, package, service, port, user, group, process, kernel-param, mount, interface)
        if is_linux:
            linux_spec = tmpdir / "linux_native.yaml"
            linux_spec.write_text(
                f"""
file:
  "{sample_file}":
    exists: true
    mode: "0640"
    owner: root
    uid: 0
    group: root
    gid: 0
    filetype: file
  "{sample_link}":
    exists: true
    filetype: symlink
    linked-to: "{sample_file}"
  "~root":
    exists: true
    filetype: directory
  "/no/such/path/xyz":
    exists: false
    mode: "0644"
package:
  bash:
    installed: true
  nonexistent-pkg-xyz-999:
    installed: false
port:
  "tcp:{http_port}":
    listening: true
    ip: ["127.0.0.1"]
  "tcp:1":
    listening: false
user:
  root:
    exists: true
    uid: 0
    gid: 0
    groups: ["root"]
    home: /root
    shell: /bin/bash
  nonexistent-usr-xyz:
    exists: false
group:
  root:
    exists: true
    gid: 0
  nonexistent-grp-xyz:
    exists: false
process:
  python3:
    running: true
  nonexistent-proc-xyz:
    running: false
kernel-param:
  kernel.ostype:
    value: Linux
mount:
  /:
    exists: true
    usage:
      and:
        - ge: 0
        - le: 100
interface:
  lo:
    exists: true
    addrs:
      contain-element: "127.0.0.1/8"
    mtu:
      gt: 0
service:
  nonexistent-svc-xyz:
    enabled: false
    running: false
""",
                encoding="utf-8",
            )
            compare_text(
                "linux/all_native_resources_doc",
                ["-g", str(linux_spec), "v", "-f", "documentation", "-o", "sort", "--no-color"],
            )
            compare_text(
                "linux/all_native_resources_json",
                ["-g", str(linux_spec), "v", "-f", "json", "-o", "sort", "--no-color"],
                mode="json",
            )

            # Test mount nonexistent behavior vs oracle
            mount_miss = tmpdir / "mount_miss.yaml"
            mount_miss.write_text("mount:\n  /no/such/mount/xyz:\n    exists: false\n", encoding="utf-8")
            compare_text(
                "linux/mount_missing_exit",
                ["-g", str(mount_miss), "v", "-f", "rspecish", "--no-color"],
                mode="exit_only",
            )

        # 5. Negative / error exit code parity (78, 3, 1, 2)
        compare_text("errors/missing_file_78", ["-g", str(tmpdir / "nope.yaml"), "v"], mode="exit_only")
        empty_spec = tmpdir / "empty.yaml"
        empty_spec.write_text("{}\n", encoding="utf-8")
        compare_text("errors/zero_tests_78", ["-g", str(empty_spec), "v"], mode="exit_only")
        bad_attr = tmpdir / "bad_attr.yaml"
        bad_attr.write_text("matching:\n  x:\n    content: 1\n    matches: 1\n    bogus: 2\n", encoding="utf-8")
        compare_text("errors/unknown_attr_78", ["-g", str(bad_attr), "v"], mode="exit_only")
        null_res = tmpdir / "null_res.yaml"
        null_res.write_text("file:\n  /etc/hosts:\n", encoding="utf-8")
        compare_text("errors/null_resource_78", ["-g", str(null_res), "v"], mode="exit_only")
        bad_tmpl = tmpdir / "bad_tmpl.yaml"
        bad_tmpl.write_text("matching:\n  x:\n    content: {{ .Vars.missing_key }}\n    matches: 1\n", encoding="utf-8")
        compare_text("errors/missing_template_key_78", ["-g", str(bad_tmpl), "v"], mode="exit_only")
        bad_yaml = tmpdir / "bad.yaml"
        bad_yaml.write_text("file: [unclosed\n", encoding="utf-8")
        compare_text("errors/malformed_yaml_78", ["-g", str(bad_yaml), "v"], mode="exit_only")
        bad_ext = tmpdir / "bad.txt"
        bad_ext.write_text("matching: {}\n", encoding="utf-8")
        compare_text("errors/unknown_ext_78", ["-g", str(bad_ext), "v"], mode="exit_only")
        loop_a = tmpdir / "loop_a.yaml"
        loop_b = tmpdir / "loop_b.yaml"
        loop_a.write_text("gossfile:\n  loop_b.yaml: {}\n", encoding="utf-8")
        loop_b.write_text("gossfile:\n  loop_a.yaml: {}\n", encoding="utf-8")
        compare_text("errors/import_cycle_78", ["-g", str(loop_a), "v"], mode="exit_only")
        compare_text("errors/bad_format_1", ["-g", str(json_spec), "v", "-f", "no_such_fmt"], mode="exit_only")
        compare_text("errors/bad_loglevel_1", ["--log-level", "BOGUS", "-g", str(json_spec), "v"], mode="exit_only")
        fail_spec = tmpdir / "fail.yaml"
        fail_spec.write_text("matching:\n  f:\n    content: 1\n    matches: 2\n", encoding="utf-8")
        compare_text("errors/retry_timeout_3", ["-g", str(fail_spec), "v", "-f", "silent", "-r", "60ms", "-s", "40ms"], mode="exit_only")

        # 6. Bidirectional add & autoadd round-trip
        rust_gen = tmpdir / "rust_gen.yaml"
        go_gen = tmpdir / "go_gen.yaml"
        for target_file, generator in [(rust_gen, candidate), (go_gen, oracle)]:
            rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "file", str(sample_file)], base_env)
            assert rc == 0, f"add file failed for {generator}: {err}"
            rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "command", "echo roundtrip"], base_env)
            assert rc == 0, f"add command failed for {generator}: {err}"
            rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "addr", f"127.0.0.1:{http_port}"], base_env)
            assert rc == 0, f"add addr failed for {generator}: {err}"
            rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "http", f"http://127.0.0.1:{http_port}/ok"], base_env)
            assert rc == 0, f"add http failed for {generator}: {err}"
            if is_linux:
                rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "user", "root"], base_env)
                assert rc == 0, f"add user failed for {generator}: {err}"
                rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "group", "root"], base_env)
                assert rc == 0, f"add group failed for {generator}: {err}"
                rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "package", "bash"], base_env)
                assert rc == 0, f"add package failed for {generator}: {err}"
                rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "kernel-param", "kernel.ostype"], base_env)
                assert rc == 0, f"add kernel-param failed for {generator}: {err}"
                rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "interface", "lo"], base_env)
                assert rc == 0, f"add interface failed for {generator}: {err}"
                rc, _, err = run_bin(generator, ["-g", str(target_file), "add", "port", f"tcp:{http_port}"], base_env)
                assert rc == 0, f"add port failed for {generator}: {err}"

        rc_go_on_rust, out_g, err_g = run_bin(oracle, ["-g", str(rust_gen), "v", "-f", "documentation", "--no-color"], base_env)
        record("roundtrip/oracle_validates_rust_add", rc_go_on_rust == 0, f"rc={rc_go_on_rust}\n{out_g}\n{err_g}")
        rc_rust_on_go, out_r, err_r = run_bin(candidate, ["-g", str(go_gen), "v", "-f", "documentation", "--no-color"], base_env)
        record("roundtrip/rust_validates_oracle_add", rc_rust_on_go == 0, f"rc={rc_rust_on_go}\n{out_r}\n{err_r}")

        if is_linux:
            rust_aa = tmpdir / "rust_aa.yaml"
            go_aa = tmpdir / "go_aa.yaml"
            run_bin(candidate, ["-g", str(rust_aa), "autoadd", "root", str(sample_file)], base_env)
            run_bin(oracle, ["-g", str(go_aa), "autoadd", "root", str(sample_file)], base_env)
            rc1, o1, e1 = run_bin(oracle, ["-g", str(rust_aa), "v", "-f", "rspecish", "--no-color"], base_env)
            record("roundtrip/oracle_validates_rust_autoadd", rc1 == 0, f"rc={rc1}\n{o1}\n{e1}")
            rc2, o2, e2 = run_bin(candidate, ["-g", str(go_aa), "v", "-f", "rspecish", "--no-color"], base_env)
            record("roundtrip/rust_validates_oracle_autoadd", rc2 == 0, f"rc={rc2}\n{o2}\n{e2}")

        # 7. Differential `serve` endpoint check (200 OK, 503 fail, Accept negotiation, Content-Type)
        for label, sp_path, expected_status in [
            ("serve_pass", json_spec, 200),
            ("serve_fail", fail_spec, 503),
        ]:
            op = find_free_port()
            cp = find_free_port()
            oproc = subprocess.Popen(
                [oracle, "-g", str(sp_path), "serve", "-l", f"127.0.0.1:{op}", "-c", "1s", "-o", "sort"],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                env=base_env,
            )
            cproc = subprocess.Popen(
                [candidate, "-g", str(sp_path), "serve", "-l", f"127.0.0.1:{cp}", "-c", "1s", "-o", "sort"],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                env=base_env,
            )
            try:
                time.sleep(0.35)
                for accept in [
                    None,
                    "application/json",
                    "application/vnd.goss-tap",
                    "application/vnd.goss-rspecish",
                    "application/vnd.goss-prometheus",
                ]:
                    def fetch(port):
                        req = urllib.request.Request(f"http://127.0.0.1:{port}/healthz")
                        if accept:
                            req.add_header("Accept", accept)
                        try:
                            with urllib.request.urlopen(req, timeout=5) as r:
                                return r.status, r.headers.get("Content-Type", ""), r.read().decode("utf-8", "replace")
                        except urllib.error.HTTPError as e:
                            return e.code, e.headers.get("Content-Type", ""), e.read().decode("utf-8", "replace")

                    os_, oct_, ob = fetch(op)
                    cs_, cct_, cb = fetch(cp)
                    want_s = 200 if accept == "application/vnd.goss-prometheus" else expected_status
                    ok = (os_ == cs_ == want_s) and (oct_ == cct_)
                    detail = ""
                    if ok and accept == "application/json":
                        ok = norm_json_obj(json.loads(ob)) == norm_json_obj(json.loads(cb))
                        if not ok:
                            detail = f"json mismatch:\noracle={ob}\ncand={cb}"
                    elif ok:
                        ok = norm_text(ob) == norm_text(cb)
                        if not ok:
                            detail = f"body mismatch:\noracle={norm_text(ob)!r}\ncand={norm_text(cb)!r}"
                    else:
                        detail = f"status oracle={os_} cand={cs_} want={want_s}; ct oracle={oct_!r} cand={cct_!r}"
                    record(f"serve/{label}/{accept or 'default'}", ok, detail)
            finally:
                oproc.terminate()
                cproc.terminate()
                try:
                    oproc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    oproc.kill()
                try:
                    cproc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    cproc.kill()
    finally:
        httpd.shutdown()
        httpd.server_close()
        dns_stop.set()
        shutil.rmtree(tmpdir, ignore_errors=True)

    total = len(results)
    passed = sum(1 for r in results if r["passed"])
    failed = total - passed
    print(f"\nDifferential summary: {passed}/{total} passed, {failed} failed.")
    if args.report_json:
        Path(args.report_json).write_text(
            json.dumps({"total": total, "passed": passed, "failed": failed, "cases": results}, indent=2),
            encoding="utf-8",
        )
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
