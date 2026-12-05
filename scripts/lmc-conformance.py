#!/usr/bin/env python3
"""Legacy-mod conformance runner (docs/prd/legacy-mod-compatibility.md
LMC-DX-003, §7.3).

Drives the corpus listed in `assets/legacy_mod_compat/corpus.toml` through the
engine, one mod at a time, and reports which acceptance rules each mod passes
and, per mechanism, how many of the mods exercising it pass. Opt-in: the mod
files are supplied locally and never checked in (LMC-LEGAL-001).

Corpus directory (`--corpus-dir`, else BYROREDUX_LMC_CORPUS): one directory per
installed mod, named by its corpus id and laid out as a mod manager deploys a
mod (its plugins at the top, its archives and loose files beside them):

    <corpus>/fnv-yup/YUP - Base Game + All DLC.esm
    <corpus>/fnv-nmc/textures/...

A mod manager's own folders can be linked in under the id
(`ln -s ~/MO2/mods/"YUP 12.0" <corpus>/fnv-yup`).

Per mod, the §7.3 rules:
  1 activate   the profile activates: the engine's `--plugin-report` (headless,
               no window) exits 0, loads each of the mod's plugins and disables
               none; a mod with no plugin has its root opened and kept. The
               profile is the mod's plugins with their masters, found in the
               game's Data directory or in another installed corpus mod, plus
               the installed corpus mods it `requires`. Preflight checks
               for evidence of each declared mechanism in the mod's own root.
               Activation is recorded separately. Rule 1 stays partial until
               engine behavior has been checked against catalog dispositions.
  2 preflight  the same run is `--preflight` (LMC-DX-001), which prints the
               plugin report first and writes `preflight.json`. Unclassified
               items, coverage gaps, and unsupported or unserved calls without
               a D5 disposition fail the rule for the mod's own root. Catalogued
               D5 gaps appear in the detail. A root that clears them is partial:
               preflight does not measure the host methods or record constructs
               §7.3 rule 2 also names (#7625).
  3 scenario   the mod's acceptance scenario (`[mod.scenario]` in the corpus):
               the engine is launched on the profile with `--bench-hold`, and
               each step's byro-dbg command must print its `expect` text. An
               `expect_advance` pattern captures a number that must increase
               from the immediately preceding step's run of the same command
  4 save       save, reload, and the removal case (LMC-SAV-002), in three engine
               processes: the first runs the `[mod.save]` `setup` steps (else
               the scenario's) at the scenario's launch place and saves; the
               second loads that save on the same profile, runs the
               `[mod.save]` `check` steps and saves again; the third loads it
               without the mod's own plugins and root, at `removal_launch`
               (else the fixture's cell), and saves again. Each load must
               complete and restore the player. The rule passes only when the
               `check` steps passed and, for a mod with plugins, the load
               without them reported what it removed; otherwise it is partial
               (#7626).

A mod passes when every rule passes; it fails when a measured rule fails; it is
incomplete when nothing failed but a rule is unmeasurable, unwritten or skipped.
Only passes count towards the pass rate, so the published rate never runs ahead
of what was checked. Rates use the full listed corpus for each selected game.
Blocked mods are reported separately, and `--mod` runs are labelled partial.

Usage:
    lmc-conformance.py [--game fnv|skyrim] [--mod ID ...] [--corpus-dir DIR] [--corpus FILE]
                       [--out DIR] [--no-scenarios] [--headless] [--gate]
    lmc-conformance.py --self-test

Exit status: 0 measured (failures included, unless --gate), 1 a failed mod
under --gate (incomplete ones do not fail it), 77 nothing to run (no corpus directory, no installed mod, no game data,
no engine, or every selected mod blocked), 2 usage errors. Standard library only; Python 3.11+.
"""
from __future__ import annotations

import argparse
import datetime
import hashlib
import importlib.util
import json
import os
import re
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass, field
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # pragma: no cover
    sys.exit("lmc-conformance: Python 3.11+ is required (tomllib)")

ROOT = Path(__file__).resolve().parent.parent
CORPUS = ROOT / "assets/legacy_mod_compat/corpus.toml"
CATALOG = ROOT / "assets/legacy_mod_compat/mechanisms.toml"
FIXTURES = ROOT / "docs/smoke-tests/fixtures"
PLUGIN_EXTENSIONS = (".esm", ".esp", ".esl")
# Corpus game → smoke fixture (data directory and archive list; one source of
# truth with the smoke gates).
FIXTURE_OF = {"fnv": "fnv", "skyrim": "skyrim_se"}
RULES = ("activate", "preflight", "scenario", "save")
SKIP = 77


def scenario_problems(scenario) -> list[str]:
    """What is wrong with a corpus scenario's shape, by the corpus gate's own rules (C14), so a draft given with
    `--corpus` cannot pass rule 3 with no step or a step that expects nothing (#7647)."""
    spec = importlib.util.spec_from_file_location("check_lmc_catalog", ROOT / "scripts/check-lmc-catalog.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.scenario_errors(scenario)


# ── plugin headers ──────────────────────────────────────────────────────────

def plugin_masters(path: Path) -> list[str]:
    """The MAST list of a TES4-family plugin header (Fallout 3 and later: a
    24-byte record header). Raises ValueError on a file that is not one."""
    with open(path, "rb") as f:
        head = f.read(24)
        if len(head) < 24 or head[:4] != b"TES4":
            raise ValueError(f"{path.name}: not a plugin (no TES4 header)")
        size = struct.unpack_from("<I", head, 4)[0]
        body = f.read(size)
    masters, at, big = [], 0, None
    while at + 6 <= len(body):
        tag = body[at:at + 4]
        length = struct.unpack_from("<H", body, at + 4)[0]
        at += 6
        if big is not None:
            length, big = big, None
        if tag == b"XXXX":
            big = struct.unpack_from("<I", body, at)[0]
        elif tag == b"MAST":
            masters.append(body[at:at + length].split(b"\0", 1)[0].decode("cp1252"))
        at += length
    return masters


def root_plugins(root: Path) -> list[Path]:
    """The plugins a mod root ships at its top level, by name."""
    return sorted((p for p in root.iterdir() if p.is_file() and p.suffix.lower() in PLUGIN_EXTENSIONS),
                  key=lambda p: p.name.lower())


# ── profiles ────────────────────────────────────────────────────────────────

@dataclass
class Profile:
    """One mod's activation profile: `data_plugins` are paths in the Data
    directory, `roots` the corpus roots lowest priority first, `root_plugins`
    the bare names of the plugins they contribute, in load order (masters
    first), and `own` the names of the mod's own plugins."""
    data_plugins: list[Path] = field(default_factory=list)
    roots: list[Path] = field(default_factory=list)
    root_plugins: list[str] = field(default_factory=list)
    own: list[str] = field(default_factory=list)
    missing: list[str] = field(default_factory=list)
    missing_mods: list[str] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)

    def engine_args(self, base_esm: Path) -> list[str]:
        """`--master` for every plugin but the last, `--esm` for the last; Data
        plugins by path, root plugins by bare name (resolved through the
        roots, LMC-ID-012). A mod with no plugin activates on the base master
        alone, its root still listed."""
        plugins = [str(p) for p in self.data_plugins] + self.root_plugins
        if not plugins:
            plugins = [str(base_esm)]
        args: list[str] = []
        for p in plugins[:-1]:
            args += ["--master", p]
        for r in self.roots:
            args += ["--mod-root", str(r)]
        return args + ["--esm", plugins[-1]]

    def without_own(self) -> "Profile":
        """The same profile with the mod's own plugins and root left out: the
        removal case of §7.3 rule 4 (LMC-SAV-002)."""
        own = {n.lower() for n in self.own}
        return Profile(data_plugins=[p for p in self.data_plugins if p.name.lower() not in own],
                       roots=self.roots[:-1],
                       root_plugins=[n for n in self.root_plugins if n.lower() not in own])


def build_profile(mod: dict, data_dir: Path, installed: dict[str, Path], corpus_by_id: dict[str, dict]) -> Profile:
    prof = Profile()
    data_files = {p.name.lower(): p for p in data_dir.iterdir() if p.is_file()} if data_dir.is_dir() else {}
    # Every installed corpus root's plugins, by lower-cased name → (root, file name).
    root_files: dict[str, tuple[Path, str]] = {}
    for root in installed.values():
        for p in root_plugins(root):
            root_files.setdefault(p.name.lower(), (root, p.name))
    own_root = installed[mod["id"]]
    seen: set[str] = set()

    def add_root(root: Path):
        if root not in prof.roots:
            prof.roots.append(root)

    def visit(name: str, path: Path | None, root: Path | None):
        key = name.lower()
        if key in seen:
            return
        seen.add(key)
        if path is None:
            if key in data_files:
                path, root = data_files[key], None
            elif key in root_files:
                root, name = root_files[key]
                path = root / name
            else:
                prof.missing.append(name)
                return
        try:
            masters = plugin_masters(path)
        except (OSError, ValueError) as e:
            prof.notes.append(str(e))
            masters = []
        for m in masters:
            visit(m, None, None)
        if root is None:
            prof.data_plugins.append(path)
        else:
            add_root(root)
            prof.root_plugins.append(path.name)

    seen_mods = {mod["id"]}

    def add_requirements(row: dict):
        for req in row.get("requires") or []:
            if req in seen_mods:
                continue
            seen_mods.add(req)
            if req in installed:
                add_requirements(corpus_by_id[req])
                for p in root_plugins(installed[req]):
                    visit(p.name, p, installed[req])
                add_root(installed[req])
            elif req in corpus_by_id or req.startswith(("fnv-", "sky-")):
                prof.missing_mods.append(req)

    add_requirements(mod)
    for p in root_plugins(own_root):
        visit(p.name, p, own_root)
        prof.own.append(p.name)
    # The mod's own root last: highest priority, as its manager would deploy it.
    if own_root in prof.roots:
        prof.roots.remove(own_root)
    prof.roots.append(own_root)
    return prof


def profile_blockers(mod: dict, profile: Profile) -> list[str]:
    blockers = []
    if profile.missing:
        blockers.append("masters not installed: " + ", ".join(profile.missing))
    if profile.missing_mods:
        blockers.append("required mods not installed: " + ", ".join(profile.missing_mods))
    if mod["kind"] in ("plugin", "total-conversion") and not profile.own:
        blockers.append(f"{mod['kind']} mod has no top-level plugin")
    return blockers


# ── rule 1: activation ──────────────────────────────────────────────────────

def judge_activation(report: str, status: int, own: list[str], root_label: str) -> tuple[bool, str]:
    """Read `--plugin-report` output: (passed, reason)."""
    if status != 0:
        lines = [l.strip() for l in report.splitlines() if l.strip()]
        why = next((l for l in lines if l.startswith("Error:")), " | ".join(lines[-3:]))
        return False, f"--plugin-report exited {status}: {why}"
    order = {m.group(1).strip().lower() for m in re.finditer(r"^\s+\d+\s{2}(\S.*)$", report, re.M)}
    for name in own:
        if re.search(rf"^disabled: {re.escape(name)} —", report, re.M | re.I):
            line = next(l for l in report.splitlines() if l.lower().startswith(f"disabled: {name.lower()} —"))
            return False, line
        if name.lower() not in order:
            return False, f"{name} is not in the load order"
    if not own:
        m = re.search(rf"^\s+\d+\s{{2}}{re.escape(root_label)}: (.*)$", report, re.M | re.I)
        if not m:
            return False, f"the report lists no mod root {root_label}"
        if "disabled" in m.group(1):
            return False, f"root {root_label}: {m.group(1)}"
        return True, f"root opened: {m.group(1)}"
    return True, f"{len(own)} plugin(s) loaded: {', '.join(own)}"


def applicable_mechanisms(catalog: list[dict], game: str, declared: str) -> set[str]:
    return {m["id"] for m in catalog if game in m["games"]
            and (m["id"] == declared or m["id"].startswith(declared + "."))}


def observed_mechanisms(root: dict | None) -> set[str]:
    if root is None or root["disabled"]:
        return set()
    observed = {mid for mid, tally in root["mechanisms"].items() if tally["count"] > 0}
    observed.update(call["mechanism"] for call in root["calls"] if call["occurrences"] > 0)
    return observed


def activation_rule(activated: bool, detail: str, mod: dict, catalog: list[dict], observed: set[str]) -> dict:
    if not activated:
        return {"status": "fail", "detail": detail}
    missing = [mid for mid in mod["mechanisms"]
               if observed.isdisjoint(applicable_mechanisms(catalog, mod["game"], mid))]
    if missing:
        detail += f"; no preflight evidence for {', '.join(missing)}"
    # The report copies dispositions from the catalog. Only an independent
    # behavior check could turn this into a full pass.
    return {"status": "partial", "detail": detail + "; disposition behavior unverified"}


# ── rule 2: preflight ───────────────────────────────────────────────────────

def require_fields(value, fields: dict, label: str) -> None:
    if not isinstance(value, dict):
        raise ValueError(f"{label} must be an object")
    for key, kind in fields.items():
        if key not in value:
            raise ValueError(f"{label} is missing {key}")
        item = value[key]
        if not isinstance(item, kind) or (kind is int and (type(item) is not int or item < 0)):
            raise ValueError(f"{label}.{key} has an invalid type or count")


def preflight_root(report, root_label: str) -> dict:
    """Validate the parts of the engine's preflight JSON the runner scores."""
    require_fields(report, {"roots": list}, "preflight")
    roots = []
    for root in report["roots"]:
        require_fields(root, {"root": str}, "preflight root")
        if root["root"] == root_label:
            roots.append(root)
    if len(roots) != 1:
        raise ValueError(f"expected one preflight root {root_label}, found {len(roots)}")
    root = roots[0]
    require_fields(root, {
        "disabled": bool, "files": int, "incomplete_count": int, "incomplete_notes": list,
        "unclassified": list, "mechanisms": dict, "not_loaded": dict, "calls": list, "catalog_calls": list,
    }, root_label)
    for key in ("unclassified", "incomplete_notes"):
        if not all(isinstance(item, str) for item in root[key]):
            raise ValueError(f"{root_label}.{key} must contain strings")
    for mid, tally in root["mechanisms"].items():
        require_fields(tally, {"disposition": str, "count": int}, f"{root_label}.mechanisms.{mid}")
    for mid, tally in root["not_loaded"].items():
        require_fields(tally, {"count": int}, f"{root_label}.not_loaded.{mid}")
    for call in root["calls"]:
        require_fields(call, {
            "function": str, "mechanism": str, "disposition": str, "compatibility": str, "occurrences": int,
        }, f"{root_label}.calls entry")
    for call in root["catalog_calls"]:
        require_fields(call, {"function": str, "served": bool, "disposition": (str, type(None))},
                       f"{root_label}.catalog_calls entry")
    return root


def unsupported_call(call: dict) -> bool:
    verdict, _, sdk = call["compatibility"].partition("; SDK ")
    # The runtime catalog verdict takes precedence over the SDK classification.
    return verdict == "not served" or (verdict != "served" and "Unsupported" in (verdict, sdk))


def preflight_rule(passed: bool, detail: str) -> dict:
    """Rule 2's record. §7.3 also names host methods and record constructs, which preflight does not measure, so
    what it does measure can fail the rule but cannot pass it (#7625)."""
    if not passed:
        return {"status": "fail", "detail": detail}
    return {"status": "partial", "detail": detail + "; host methods and record constructs unmeasured"}


def judge_preflight(root: dict) -> tuple[bool, str]:
    """Score the mod's validated preflight root: (passed, reason)."""
    if root["disabled"]:
        return False, "the mod root is disabled"
    if incomplete := root["incomplete_count"]:
        shown = "; ".join(root["incomplete_notes"][:3])
        return False, f"{incomplete} preflight coverage gap(s): {shown}"
    if root["files"] == 0:
        return False, "the mod root is empty"
    failures = []
    unclassified = root["unclassified"]
    if unclassified:
        shown = "; ".join(unclassified[:3]) + (f"; … {len(unclassified) - 3} more" if len(unclassified) > 3 else "")
        failures.append(f"{len(unclassified)} unclassified: {shown}")
    calls = root["calls"]
    catalog_calls = root["catalog_calls"]
    unserved = [call for call in calls if unsupported_call(call)]
    unserved.extend(call for call in catalog_calls if not call["served"])
    gaps = sorted({f"{call['function']} ({call['disposition'] or 'no disposition'})"
                   for call in unserved if call["disposition"] != "D5"})
    if gaps:
        shown = ", ".join(gaps[:5]) + (f", … {len(gaps) - 5} more" if len(gaps) > 5 else "")
        failures.append(f"Unsupported or unserved calls require a D5 disposition. {shown}")
    if failures:
        return False, " | ".join(failures)

    counts: dict[str, int] = {}
    for mech in root["mechanisms"].values():
        counts[mech["disposition"]] = counts.get(mech["disposition"], 0) + mech["count"]
    for call in calls:
        counts[call["disposition"]] = counts.get(call["disposition"], 0) + call["occurrences"]
    # Items that will not load (#7603) are not D1: they are listed apart, never counted as working.
    not_loaded = sum(v["count"] for v in root["not_loaded"].values())
    if not_loaded:
        counts["not loaded"] = not_loaded
    tally = ", ".join(f"{d} {n}" for d, n in sorted(counts.items())) or "nothing classified"
    d5 = [c["function"] for c in calls + catalog_calls if c["disposition"] == "D5"]
    d5 += [m for m, v in root["mechanisms"].items() if v["disposition"] == "D5"]
    return True, tally + (f"; catalogued D5: {', '.join(sorted(set(d5))[:5])}" if d5 else "")


# ── rule 3: scenario ────────────────────────────────────────────────────────

def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


# What the engine prints when the machine has no usable Vulkan device (`crates/renderer/src/vulkan`): a host
# problem, not a verdict on the mod.
NO_GPU = ("Failed to load Vulkan loader", "No Vulkan-capable GPU found", "No suitable GPU found")


def host_problem_in(engine_stderr: str) -> bool:
    return any(message in engine_stderr for message in NO_GPU)


def reply_error(returncode: int, stderr: str) -> str | None:
    """Why a byro-dbg run's answer cannot be trusted: it exited non-zero, or the engine replied with an error
    (byro-dbg prints those to stderr as `Error: ...` and still exits 0)."""
    if returncode != 0:
        return f"byro-dbg exited {returncode}"
    for line in stderr.splitlines():
        if line.startswith(("Error:", "Send error:", "Receive error:", "Failed to connect")):
            return line.strip()
    return None


class EngineSession:
    """One engine process held open with `--bench-hold` and driven through
    byro-dbg: rule 3's scenario and rule 4's save legs. Its command line and
    output land in `<work>/<label>.{cmd,stdout,stderr}`; a shared save
    directory carries a save from one session to the next."""

    def __init__(self, engine: Path, dbg: Path, args: list[str], work: Path, label: str, headless: bool,
                 timeout: float, bench_frames: int = 60):
        self.dbg, self.work, self.label, self.timeout = dbg, work, label, timeout
        self.port = free_port()
        self.env = dict(os.environ, BYRO_DEBUG_PORT=str(self.port), BYRO_DEBUG_SERVER="1",
                        BYROREDUX_SETTINGS_PATH=str(work / "settings.toml"),
                        BYROREDUX_SAVE_DIR=str(work / "saves"),
                        RUST_LOG=os.environ.get("RUST_LOG", "warn,byroredux::save_io=info"))
        self.prefix: list[str] = []
        if headless:
            self.env.pop("WAYLAND_DISPLAY", None)
            self.env.pop("XDG_SESSION_TYPE", None)
            self.prefix = ["xvfb-run", "-a"]
        self.cmd = self.prefix + [str(engine)] + args + ["--bench-frames", str(bench_frames), "--bench-hold"]
        self.stderr_path = work / f"{label}.stderr"
        self.proc: subprocess.Popen | None = None
        # Set by `start()` when the host, not the engine or the mod, is why it could not run (#7647).
        self.host_problem = False
        # Set by `run()` when byro-dbg failed or the engine answered with an error (#7647).
        self.last_error: str | None = None

    def start(self) -> str | None:
        """Launch and wait for `bench-hold:`; an error message, or None."""
        if self.prefix and not shutil.which("xvfb-run"):
            self.host_problem = True
            return "--headless needs xvfb-run"
        (self.work / f"{self.label}.cmd").write_text(" ".join(self.cmd) + "\n")
        with open(self.work / f"{self.label}.stdout", "wb") as out, open(self.stderr_path, "wb") as err:
            self.proc = subprocess.Popen(self.cmd, env=self.env, stdout=out, stderr=err, start_new_session=True)
        deadline = time.monotonic() + self.timeout
        while b"bench-hold:" not in self.stderr_path.read_bytes():
            if self.proc.poll() is not None:
                self.host_problem = host_problem_in(self.stderr_path.read_text(errors="replace"))
                return f"engine exited {self.proc.returncode} before bench-hold (see {self.stderr_path})"
            if time.monotonic() > deadline:
                return f"no bench-hold within {self.timeout:.0f} s (see {self.stderr_path})"
            time.sleep(0.5)
        return None

    def run(self, command: str, log_name: str) -> str:
        """One byro-dbg command's output (also written to `<work>/<log_name>`)."""
        res = subprocess.run([str(self.dbg)], input=f"{command}\n.quit\n", capture_output=True, text=True,
                             env=dict(os.environ, BYRO_DEBUG_PORT=str(self.port)), timeout=60)
        text = (res.stdout + res.stderr).replace("\\n", "\n")
        (self.work / log_name).write_text(text)
        self.last_error = reply_error(res.returncode, res.stderr)
        return text

    def log(self) -> str:
        return self.stderr_path.read_text(errors="replace")

    def stop(self) -> None:
        if self.proc is not None and self.proc.poll() is None:
            os.killpg(self.proc.pid, signal.SIGTERM)
            try:
                self.proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                os.killpg(self.proc.pid, signal.SIGKILL)
                self.proc.wait()


def value_advanced(pattern: str, before: str, after: str) -> bool:
    try:
        capture = re.compile(pattern)
        if capture.groups != 1:
            return False
        first = capture.search(before)
        second = capture.search(after)
        if first is None or second is None:
            return False
        return float(second[1]) > float(first[1])
    except (TypeError, ValueError, re.error):
        return False


def run_steps(session: EngineSession, steps: list[dict], work: Path, stem: str) -> str | None:
    """Send each step's command and require its answer; why the first failed step failed, or None."""
    previous_cmd, previous_text = None, ""
    for i, step in enumerate(steps, 1):
        time.sleep(float(step.get("wait_s", 0)))
        text = session.run(step["cmd"], f"{stem}{i}.log")
        if error := getattr(session, "last_error", None):
            return f"step {i} `{step['cmd']}`: {error} (see {work}/{stem}{i}.log)"
        if step["expect"] not in text:
            return f"step {i} `{step['cmd']}`: expected '{step['expect']}' (see {work}/{stem}{i}.log)"
        if (pattern := step.get("expect_advance")) is not None:
            if previous_cmd != step["cmd"] or not value_advanced(pattern, previous_text, text):
                return f"step {i} `{step['cmd']}`: expected '{pattern}' to advance (see {stem}{i-1}.log and {stem}{i}.log in {work})"
        previous_cmd, previous_text = step["cmd"], text
    return None


def run_scenario(scenario: dict, engine: Path, dbg: Path, base_args: list[str], work: Path,
                 headless: bool, timeout: float) -> tuple[str, str]:
    """Rule 3: (`pass`, `fail` or `skipped`, why); `skipped` when the host cannot run an engine window (#7647)."""
    if problems := scenario_problems(scenario):
        return "fail", "invalid scenario: " + "; ".join(problems)
    session = EngineSession(engine, dbg, base_args + list(scenario.get("launch") or []), work, "scenario",
                            headless, timeout, int(scenario.get("bench_frames", 60)))
    try:
        error = session.start()
        if error:
            return ("skipped" if session.host_problem else "fail"), error
        if why := run_steps(session, scenario["step"], work, "step"):
            return "fail", why
        return "pass", f"{len(scenario['step'])} step(s) passed"
    except subprocess.TimeoutExpired:
        return "fail", "byro-dbg timed out"
    finally:
        session.stop()


# ── rule 4: save, reload, removal ───────────────────────────────────────────

LOADED = "save load: load complete"
# Logged only when the saved pose was applied; the completion line is logged either way.
RESTORED = "save load: restored player pose"
# A save whose location the removed plugin took: no saved pose applies there (LMC-SAV-002).
RELOCATED = "is in no loaded plugin"
ABORTED = "save load ABORTED"


def load_outcome(log: str, before: int) -> str | None:
    """A live load's outcome from the engine log, given how many loads had
    completed before it was queued: "done", "aborted: <why>", or None while it
    is still running."""
    for line in log.splitlines():
        if ABORTED in line:
            return "aborted: " + line.split(ABORTED, 1)[1].strip(" —-")
    return "done" if log.count(LOADED) > before else None


def save_rule_record(has_plugins: bool, checked: int, removed: list[str]) -> dict:
    """Rule 4's record after every leg loaded and saved: a pass only for what was observed of the mod's state."""
    unmeasured = []
    if not checked:
        unmeasured.append("no [[mod.save.check]] step compares state after the load")
    if has_plugins and not removed:
        unmeasured.append("the load without the mod reported nothing removed, so the save is not shown to hold its forms")
    detail = "saved, reloaded and loaded without the mod"
    if checked:
        detail += f"; {checked} state check(s) passed after the load"
    if removed:
        detail += f"; removal report: {removed[0]}"
    if unmeasured:
        return {"status": "partial", "detail": f"{detail}; unmeasured: {' and '.join(unmeasured)}"}
    return {"status": "pass", "detail": detail}


def removal_report(log: str, own: list[str]) -> list[str]:
    """The load report's lines that name the mod's own plugins as not loaded."""
    names = {n.lower() for n in own}
    return [line.split("save load: ", 1)[1] for line in log.splitlines()
            if "is not loaded: " in line and "save load: " in line
            and line.split("save load: ", 1)[1].split(" is not loaded", 1)[0].lower() in names]


def run_save_rule(prof: Profile, base_esm: Path, launch: list[str], removal_launch: list[str], setup: list[dict],
                  checks: list[dict], archive_args: list[str], engine: Path, dbg: Path, work: Path, headless: bool,
                  timeout: float, bench_frames: int = 60) -> dict:
    """§7.3 rule 4: put the mod's state in a save (`setup`); reload it in a fresh process on the profile and compare
    (`checks`); load it in a process without the mod (LMC-SAV-002). Every save accepted, every load complete."""
    def failed(detail: str) -> dict:
        return {"status": "fail", "detail": detail}

    shutil.rmtree(work / "saves", ignore_errors=True)
    lean = prof.without_own()
    legs = [("save-1", prof.engine_args(base_esm), launch, None, 1, setup),
            ("save-2", prof.engine_args(base_esm), launch, 1, 2, checks),
            ("save-3", lean.engine_args(base_esm), removal_launch, 1, 3, [])]
    removed: list[str] = []
    for label, args, place, load, save, steps in legs:
        session = EngineSession(engine, dbg, args + archive_args + place, work, label, headless, timeout, bench_frames)
        try:
            error = session.start()
            if error:
                if session.host_problem:
                    return {"status": "skipped", "detail": f"{label}: {error}"}
                return failed(f"{label}: {error}")
            # A boot-time force-greet holds the dialogue page (the FNV fixture's saloon); end it if one opened.
            for _ in range(3):
                if "dialogue.end: ended" in session.run("dialogue.end", f"{label}.dialogue"):
                    break
                time.sleep(0.5)
            if load is not None:
                before, restored = session.log().count(LOADED), session.log().count(RESTORED)
                if f"queued load of slot {load}" not in session.run(f"load {load}", f"{label}.load"):
                    return failed(f"{label}: load {load} was not queued (see {work}/{label}.load)")
                deadline = time.monotonic() + timeout
                while (outcome := load_outcome(session.log(), before)) is None:
                    if session.proc is not None and session.proc.poll() is not None:
                        return failed(f"{label}: the engine exited loading slot {load}")
                    if time.monotonic() > deadline:
                        return failed(f"{label}: load {load} did not complete within {timeout:.0f} s")
                    time.sleep(0.5)
                if outcome != "done":
                    return failed(f"{label}: load {load} {outcome}")
                if session.log().count(RESTORED) <= restored and not (label == "save-3" and RELOCATED in session.log()):
                    return failed(f"{label}: load {load} completed without restoring the player")
                time.sleep(2)
                if label == "save-3":
                    removed = removal_report(session.log(), prof.own)
            if why := run_steps(session, steps, work, f"{label}.step"):
                return failed(f"{label}: {why}")
            if f"saved slot {save}" not in session.run(f"save {save}", f"{label}.save"):
                return failed(f"{label}: save {save} was not accepted (see {work}/{label}.save)")
        except subprocess.TimeoutExpired:
            return failed(f"{label}: byro-dbg timed out")
        finally:
            session.stop()
    return save_rule_record(bool(prof.own), len(checks), removed)


# ── aggregation ─────────────────────────────────────────────────────────────

def mod_verdict(rules: dict[str, dict]) -> str:
    """`blocked` (the profile does not resolve), `fail` (a measured rule
    failed), `pass` (every rule passed), else `incomplete` (nothing failed, but
    a rule is unmeasurable, unwritten or skipped)."""
    statuses = [r["status"] for r in rules.values()]
    if rules["activate"]["status"] == "blocked":
        return "blocked"
    if "fail" in statuses:
        return "fail"
    return "pass" if all(st == "pass" for st in statuses) else "incomplete"


def summarise(results: list[dict], corpus: list[dict], catalog: list[dict]) -> dict:
    """Per game and per mechanism: mods run, activated and fully passed.
    Every applicable component of a bare declaration has the mod in its
    denominator. A component passes when every such mod passed and supplied
    its own evidence for that component (§7.3)."""
    by_id = {r["id"]: r for r in results}
    games: dict[str, dict] = {}
    for m in corpus:
        g = games.setdefault(m["game"], {"listed": 0, "run": 0, "blocked": 0, "activated": 0, "passed": 0,
                                         "mechanisms": {}})
        g["listed"] += 1
        r = by_id.get(m["id"])
        activated = passed = scored = False
        if r is not None:
            g["run"] += 1
            g["blocked"] += r["verdict"] == "blocked"
            scored = r["verdict"] != "blocked"
            activated = r["profile_activated"]
            passed = r["verdict"] == "pass"
        g["activated"] += activated
        g["passed"] += passed
        components = {component for mid in m["mechanisms"]
                      for component in (applicable_mechanisms(catalog, m["game"], mid) or {mid})}
        for mech in sorted(components):
            row = g["mechanisms"].setdefault(mech, {"mods": 0, "measured": 0, "activated": 0, "passed": 0})
            row["mods"] += 1
            observed = r is not None and mech in r["observed_mechanisms"]
            row["measured"] += scored and observed
            row["activated"] += activated and observed
            row["passed"] += passed and observed
    for g in games.values():
        for row in g["mechanisms"].values():
            row["status"] = "pass" if row["passed"] == row["mods"] else "open"
    return games


def print_summary(results: list[dict], games: dict, partial_selection: bool) -> None:
    for r in results:
        print(f"lmc-conformance: {r['id']}: {r['verdict'].upper()}")
        for rule in RULES:
            st = r["rules"][rule]
            print(f"    {rule:9} {st['status']:8} {st['detail']}")
        for n in r.get("notes", []):
            print(f"    note: {n}")
    for game, g in games.items():
        selection = "partial (--mod), " if partial_selection else ""
        print(f"lmc-conformance: {game}: {selection}ran {g['run']} of {g['listed']} listed, {g['blocked']} blocked; "
              f"activated {g['activated']}/{g['listed']}, passed {g['passed']}/{g['listed']}")
        for mech in sorted(g["mechanisms"], key=lambda k: (k[0], int(re.sub(r'\D', '', k) or 0))):
            row = g["mechanisms"][mech]
            print(f"    {mech:4} {row['status']:4}  mods {row['mods']}, measured {row['measured']}, "
                  f"activated {row['activated']}, passed {row['passed']}")


# ── driver ──────────────────────────────────────────────────────────────────

def fixture(game: str) -> tuple[Path, list[str], list[str]]:
    """The game's Data directory, archive arguments and default place (the P1
    cell and camera pose, with the player), from its smoke fixture."""
    env_file = FIXTURES / f"{FIXTURE_OF[game]}.env"
    script = (f'source "{env_file}"; printf "%s\\0" "${{FIXTURE_DATA_ENV}}" "${{FIXTURE_DATA_DEFAULT}}" '
              f'"${{FIXTURE_ESM}}" "${{P1_CELL}}" "${{P1_CAMERA_POS}}" "${{P1_CAMERA_FORWARD}}" '
              f'"${{FIXTURE_ARCHIVE_ARGS[@]}}"')
    out = subprocess.run(["bash", "-c", script], capture_output=True, check=True).stdout.decode().split("\0")[:-1]
    data_env, data_default, esm, cell, pos, forward, archives = out[0], out[1], out[2], out[3], out[4], out[5], out[6:]
    data = Path(os.environ.get(data_env) or data_default)
    args = [a if a.startswith("--") else str(data / a) for a in archives]
    place = ["--cell", cell, "--player", "--radius", "1", "--camera-pos", pos, "--camera-forward", forward]
    return data / esm, args, place


def newest_executable(candidates: list[Path]) -> Path | None:
    """The most recently built of the executable `candidates` (a stale release build must not shadow a newer
    debug one, #7647)."""
    built = [p for p in candidates if p.is_file() and os.access(p, os.X_OK)]
    return max(built, key=lambda p: p.stat().st_mtime, default=None)


def find_binary(name: str, explicit: str | None) -> Path | None:
    if explicit:
        return Path(explicit) if Path(explicit).is_file() else None
    return newest_executable([ROOT / "target" / d / name for d in ("release", "debug")])


def nothing_measured(results: list[dict]) -> bool:
    """True when no selected mod got past activation's `blocked`: the run measured nothing (#7647)."""
    return all(r["verdict"] == "blocked" for r in results)


def sha256_of(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def provenance(engine: Path, corpus: Path, corpus_dir: Path, argv: list[str]) -> dict:
    """What a published number came from: the engine binary and its build time, the repository state, the corpus and
    catalog files, and the command line (#7647)."""
    def git(*args: str) -> str | None:
        try:
            done = subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True, timeout=30)
        except (OSError, subprocess.TimeoutExpired):
            return None
        return done.stdout.strip() if done.returncode == 0 else None

    built = datetime.datetime.fromtimestamp(engine.stat().st_mtime, datetime.timezone.utc)
    return {
        "engine": str(engine),
        "engine_built_utc": built.isoformat(timespec="seconds"),
        "repo_head": git("rev-parse", "HEAD"),
        "repo_dirty": bool(git("status", "--porcelain", "--untracked-files=no")),
        "corpus": str(corpus), "corpus_sha256": sha256_of(corpus), "corpus_dir": str(corpus_dir),
        "catalog_sha256": sha256_of(CATALOG),
        "argv": argv,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Legacy-mod conformance runner (LMC-DX-003).")
    ap.add_argument("--game", choices=sorted(FIXTURE_OF), action="append")
    ap.add_argument("--mod", action="append", help="corpus id (repeatable); default every installed mod")
    ap.add_argument("--corpus-dir", default=os.environ.get("BYROREDUX_LMC_CORPUS"))
    ap.add_argument("--corpus", type=Path, default=CORPUS,
                    help="corpus file (default the checked-in one; another to draft scenarios against)")
    ap.add_argument("--out", help="work directory (default a new /tmp/byro-lmc-conformance.*)")
    ap.add_argument("--no-scenarios", action="store_true", help="rules 1 and 2 only: no window, no Vulkan")
    ap.add_argument("--headless", action="store_true", help="run scenarios under xvfb-run")
    ap.add_argument("--timeout", type=float, default=300.0, help="seconds to reach bench-hold")
    ap.add_argument("--gate", action="store_true", help="exit 1 when an installed mod fails")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.self_test:
        return self_test()

    if not a.corpus_dir or not Path(a.corpus_dir).is_dir():
        print("lmc-conformance: SKIP -- no corpus directory (--corpus-dir or BYROREDUX_LMC_CORPUS)")
        return SKIP
    corpus_dir = Path(a.corpus_dir).resolve()
    engine = find_binary("byroredux", os.environ.get("BYRO_BIN"))
    if engine is None:
        print("lmc-conformance: SKIP -- missing engine binary (cargo build -p byroredux, or set BYRO_BIN)")
        return SKIP
    dbg = find_binary("byro-dbg", os.environ.get("BYRO_DBG_BIN"))
    catalog = tomllib.loads(CATALOG.read_text(encoding="utf-8"))["mechanism"]
    corpus = tomllib.loads(a.corpus.read_text(encoding="utf-8"))["mod"]
    corpus_by_id = {m["id"]: m for m in corpus}
    games = a.game or sorted(FIXTURE_OF)
    corpus = [m for m in corpus if m["game"] in games]
    unknown = set(a.mod or []) - {m["id"] for m in corpus}
    if unknown:
        print(f"lmc-conformance: unknown corpus id(s) for {games}: {', '.join(sorted(unknown))}", file=sys.stderr)
        return 2
    # Not resolved: the engine names a root by its directory as given (LMC-ID-012), so a linked mod-manager
    # folder keeps its corpus id.
    installed = {m["id"]: corpus_dir / m["id"] for m in corpus if (corpus_dir / m["id"]).is_dir()}
    targets = [m for m in corpus if m["id"] in installed and (not a.mod or m["id"] in a.mod)]
    if not targets:
        print(f"lmc-conformance: SKIP -- no corpus mod for {games} is installed under {corpus_dir}")
        return SKIP
    work = Path(a.out) if a.out else Path(tempfile.mkdtemp(prefix="byro-lmc-conformance."))
    work.mkdir(parents=True, exist_ok=True)
    print(f"lmc-conformance: engine {engine}, corpus {corpus_dir}, logs in {work}")

    results = []
    for game in games:
        mods = [m for m in targets if m["game"] == game]
        if not mods:
            continue
        base_esm, archive_args, default_place = fixture(game)
        if not base_esm.is_file():
            print(f"lmc-conformance: SKIP {game} -- missing {base_esm} (set the fixture's data variable)")
            continue
        for mod in mods:
            mwork = work / mod["id"]
            mwork.mkdir(exist_ok=True)
            prof = build_profile(mod, base_esm.parent, installed, corpus_by_id)
            rules: dict[str, dict] = {}
            ok, observed = False, set()
            if blockers := profile_blockers(mod, prof):
                rules["activate"] = {"status": "blocked", "detail": "; ".join(blockers)}
                for rule in ("preflight", "scenario", "save"):
                    rules[rule] = {"status": "blocked", "detail": "profile does not resolve"}
            else:
                args = prof.engine_args(base_esm)
                # One headless run serves rules 1 and 2: `--preflight` prints the plugin report first.
                preflight_json = mwork / "preflight.json"
                preflight_json.unlink(missing_ok=True)
                run = [str(engine)] + args + ["--preflight", "--preflight-json", str(preflight_json)]
                (mwork / "activate.cmd").write_text(" ".join(run) + "\n")
                try:
                    res = subprocess.run(run, capture_output=True, text=True, timeout=1800)
                    report, status = res.stdout + res.stderr, res.returncode
                except subprocess.TimeoutExpired:
                    report, status = "Error: --preflight did not finish within 1800 s", -1
                (mwork / "activate.log").write_text(report)
                own_root = installed[mod["id"]].name.lower()
                ok, why = judge_activation(report, status, prof.own, own_root)
                root = None
                if status != 0:
                    pok, pwhy = False, "the preflight process did not complete"
                else:
                    try:
                        root = preflight_root(json.loads(preflight_json.read_text(encoding="utf-8")), own_root)
                    except (ValueError, OSError) as error:
                        pok, pwhy = False, f"invalid preflight report: {error}"
                    else:
                        pok, pwhy = judge_preflight(root)
                if ok and (root is None or root["disabled"] or root["files"] == 0):
                    ok, why = False, pwhy
                observed = observed_mechanisms(root)
                rules["activate"] = activation_rule(ok, why, mod, catalog, observed)
                rules["preflight"] = preflight_rule(pok, pwhy)
                scenario = mod.get("scenario")
                if not isinstance(scenario, dict):
                    rules["scenario"] = {"status": "missing", "detail": "no acceptance scenario written (§7.3 rule 3)"}
                elif a.no_scenarios:
                    rules["scenario"] = {"status": "skipped", "detail": "--no-scenarios"}
                elif dbg is None:
                    rules["scenario"] = {"status": "skipped", "detail": "missing byro-dbg (cargo build -p byro-dbg)"}
                elif not ok:
                    rules["scenario"] = {"status": "fail", "detail": "the profile did not activate"}
                else:
                    sstatus, swhy = run_scenario(scenario, engine, dbg, args + archive_args, mwork, a.headless,
                                                 a.timeout)
                    rules["scenario"] = {"status": sstatus, "detail": swhy}
                # Rule 4 saves where the scenario plays, else at the fixture's cell; it needs a window like rule 3.
                if a.no_scenarios:
                    rules["save"] = {"status": "skipped", "detail": "--no-scenarios"}
                elif dbg is None:
                    rules["save"] = {"status": "skipped", "detail": "missing byro-dbg (cargo build -p byro-dbg)"}
                elif not ok:
                    rules["save"] = {"status": "fail", "detail": "the profile did not activate"}
                else:
                    spec = mod.get("save") or {}
                    played = scenario if isinstance(scenario, dict) else {}
                    # The removal load has its own place: the scenario's may be a cell the mod adds.
                    launch, removal = (place if "--player" in place else place + ["--player"] for place in
                                       (list(played.get("launch") or default_place),
                                        list(spec.get("removal_launch") or default_place)))
                    rules["save"] = run_save_rule(prof, base_esm, launch, removal,
                                                  spec.get("setup") or played.get("step") or [], spec.get("check") or [],
                                                  archive_args, engine, dbg, mwork, a.headless, a.timeout,
                                                  int(played.get("bench_frames", 60)))
            rules = {k: rules[k] for k in RULES}
            results.append({"id": mod["id"], "game": game, "verdict": mod_verdict(rules), "rules": rules,
                            "profile_activated": ok, "observed_mechanisms": sorted(observed),
                            "profile": {"data_plugins": [p.name for p in prof.data_plugins],
                                        "roots": [r.name for r in prof.roots],
                                        "root_plugins": prof.root_plugins},
                            "notes": prof.notes})
    if not results:
        return SKIP
    selected_games = {m["game"] for m in corpus if not a.mod or m["id"] in a.mod}
    summary = summarise(results, [m for m in corpus if m["game"] in selected_games], catalog)
    partial_selection = bool(a.mod)
    (work / "results.json").write_text(json.dumps(
        {"mods": results, "games": summary, "partial_selection": partial_selection,
         "provenance": provenance(engine, a.corpus, corpus_dir, sys.argv[1:])}, indent=2) + "\n")
    print_summary(results, summary, partial_selection)
    print(f"lmc-conformance: results in {work / 'results.json'}")
    if nothing_measured(results):
        print("lmc-conformance: SKIP -- every selected mod is blocked, so nothing was measured")
        return SKIP
    failed = any(r["verdict"] == "fail" for r in results)
    return 1 if (a.gate and failed) else 0


# ── self-test ───────────────────────────────────────────────────────────────

def _plugin(masters: list[str]) -> bytes:
    def sub(tag: bytes, data: bytes) -> bytes:
        return tag + struct.pack("<H", len(data)) + data
    body = sub(b"HEDR", struct.pack("<fII", 1.34, 0, 0x800))
    for m in masters:
        body += sub(b"MAST", m.encode() + b"\0") + sub(b"DATA", b"\0" * 8)
    return b"TES4" + struct.pack("<III", len(body), 0, 0) + b"\0" * 8 + body


def self_test() -> int:
    ok = True

    def check(label: str, cond: bool, got=None):
        nonlocal ok
        if not cond:
            ok = False
            print(f"self-test FAIL: {label}" + (f": got {got!r}" if got is not None else ""))

    with tempfile.TemporaryDirectory() as tmp:
        t = Path(tmp)
        data, corpus = t / "Data", t / "corpus"
        for d in (data, corpus / "fnv-a", corpus / "fnv-b", corpus / "fnv-tex" / "textures", corpus / "fnv-c"):
            d.mkdir(parents=True)
        (data / "FalloutNV.esm").write_bytes(_plugin([]))
        (data / "DeadMoney.esm").write_bytes(_plugin(["FalloutNV.esm"]))
        (corpus / "fnv-a" / "Shared.esm").write_bytes(_plugin(["FalloutNV.esm"]))
        (corpus / "fnv-b" / "ModB.esp").write_bytes(_plugin(["FALLOUTNV.ESM", "DeadMoney.esm", "shared.esm"]))
        (corpus / "fnv-c" / "ModC.esp").write_bytes(_plugin(["FalloutNV.esm", "Absent.esm"]))
        (corpus / "fnv-tex" / "textures" / "x.dds").write_bytes(b"x")
        check("MAST list read", plugin_masters(corpus / "fnv-b" / "ModB.esp") == ["FALLOUTNV.ESM", "DeadMoney.esm",
                                                                                 "shared.esm"])
        installed = {i: (corpus / i) for i in ("fnv-a", "fnv-b", "fnv-c", "fnv-tex")}
        by_id = {i: {"id": i} for i in installed}
        by_id["fnv-tex"]["requires"] = ["fnv-dependency"]
        p = build_profile({"id": "fnv-b", "requires": ["fnv-tex", "fnv-zzz"]}, data, installed, by_id)
        check("data masters by case-folded name, in master order",
              [x.name for x in p.data_plugins] == ["FalloutNV.esm", "DeadMoney.esm"], p.data_plugins)
        check("a master from another corpus root", p.root_plugins == ["Shared.esm", "ModB.esp"], p.root_plugins)
        check("roots: required and master roots first, own root last",
              [r.name for r in p.roots] == ["fnv-tex", "fnv-a", "fnv-b"], p.roots)
        check("missing direct and transitive required mods block the profile",
              profile_blockers({"kind": "plugin"}, p) == ["required mods not installed: fnv-dependency, fnv-zzz"])
        args = p.engine_args(data / "FalloutNV.esm")
        check("engine args: last plugin is --esm, roots listed",
              args[-2:] == ["--esm", "ModB.esp"] and args.count("--mod-root") == 3, args)
        c = build_profile({"id": "fnv-c"}, data, installed, by_id)
        check("a missing master blocks the profile", c.missing == ["Absent.esm"], c.missing)
        tex = build_profile({"id": "fnv-tex"}, data, installed, by_id)
        check("an asset-only mod activates on the base master",
              not profile_blockers({"kind": "assets"}, tex)
              and tex.engine_args(data / "FalloutNV.esm")[-2:] == ["--esm", str(data / "FalloutNV.esm")])
        nested = corpus / "fnv-tex" / "Data"
        nested.mkdir()
        (nested / "Misplaced.esp").write_bytes(_plugin(["FalloutNV.esm"]))
        misplaced = build_profile({"id": "fnv-tex"}, data, installed, by_id)
        for kind in ("plugin", "total-conversion"):
            check(f"{kind} with only a nested plugin is blocked",
                  profile_blockers({"kind": kind}, misplaced) == [f"{kind} mod has no top-level plugin"])

    good = ("load order (3):\n    0  FalloutNV.esm\n    1  Shared.esm\n    2  ModB.esp\n"
            "mod roots (1), lowest priority first:\n    0  fnv-tex: 0 plugins (0 in the profile), 0 archives, 1 loose file\n")
    check("activation passes", judge_activation(good, 0, ["ModB.esp"], "x")[0])
    check("a non-zero exit fails", not judge_activation(good, 1, ["ModB.esp"], "x")[0])
    err = judge_activation("noise\nError: cannot be activated\nmore\n", 1, ["ModB.esp"], "x")[1]
    check("a failure names the engine's Error line", err.endswith("Error: cannot be activated"), err)
    check("a plugin absent from the order fails", not judge_activation(good, 0, ["Other.esp"], "x")[0])
    dis = good + "disabled: ModB.esp — its master Absent.esm is not in the profile\n"
    check("a disabled plugin fails", not judge_activation(dis, 0, ["ModB.esp"], "x")[0])
    check("an asset root that opens passes", judge_activation(good, 0, [], "fnv-tex")[0])
    def scan(**overrides):
        return {"root": "mod", "disabled": False, "files": 1, "unclassified": [],
                "incomplete_count": 0, "incomplete_notes": [], "mechanisms": {}, "not_loaded": {},
                "calls": [], "catalog_calls": [], **overrides}

    def score(root):
        return judge_preflight(preflight_root({"roots": [root]}, "mod"))

    clean = scan(mechanisms={"R1": {"disposition": "D1", "count": 1}},
                 calls=[{"function": "Ar_Map", "mechanism": "S4.uncovered", "disposition": "D5",
                         "occurrences": 2, "compatibility": "Unsupported"}])
    pok, pwhy = score(clean)
    check("rule 2: a classified root passes and names its catalogued D5", pok and "D5 2" in pwhy and "Ar_Map" in pwhy, pwhy)
    library_call = {"function": "evalLuaStr", "mechanism": "S4.covered", "disposition": "D4", "occurrences": 2,
                    "compatibility": "not catalogued; SDK Unsupported"}
    preflight = scan(calls=[library_call])
    pok, pwhy = score(preflight)
    check("rule 2: an unsupported D4 library call fails", not pok and "evalLuaStr (D4)" in pwhy, pwhy)
    library_call["compatibility"] = "served; SDK Unsupported"
    check("rule 2: a served call passes despite the SDK label", score(preflight)[0])
    library_call["compatibility"] = "not served; SDK Mapped"
    check("rule 2: an unserved D4 mapped call fails", not score(preflight)[0])

    catalog_call = {"function": "Form.SetName", "served": False, "disposition": None}
    preflight = scan(catalog_calls=[catalog_call])
    pok, pwhy = score(preflight)
    check("rule 2: an unserved catalog-only function fails", not pok and "Form.SetName (no disposition)" in pwhy, pwhy)
    preflight["unclassified"] = ["another-missing-call"]
    pok, pwhy = score(preflight)
    check("rule 2: reports unserved functions alongside unclassified items",
          not pok and "another-missing-call" in pwhy and "Form.SetName" in pwhy, pwhy)
    preflight["unclassified"] = []
    catalog_call["disposition"] = "D5"
    pok, pwhy = score(preflight)
    check("rule 2: an explicitly catalogued D5 gap passes and is named", pok and "Form.SetName" in pwhy, pwhy)

    check("rule 2: clearing what preflight measures is partial, not a pass",
          preflight_rule(True, "D1 1") == {"status": "partial", "detail": "D1 1; host methods and record constructs unmeasured"})
    check("rule 2: a preflight failure fails the rule", preflight_rule(False, "x") == {"status": "fail", "detail": "x"})
    check("rule 2: an unclassified item fails", not score(scan(unclassified=["NVSE/Plugins/x.dll"]))[0])
    partial = scan(incomplete_count=1, incomplete_notes=["cannot read script"])
    check("rule 2: an incomplete mod root fails", score(partial) == (False, "1 preflight coverage gap(s): cannot read script"))
    check("rule 2: empty root fails", score(scan(files=0)) == (False, "the mod root is empty"))
    for key in scan().keys() - {"root"}:
        missing = scan()
        del missing[key]
        try:
            score(missing)
        except ValueError as error:
            check(f"missing {key} is reported", key in str(error), str(error))
        else:
            check(f"missing {key} fails validation", False)
    for invalid in (None, {"roots": []}, {"roots": [scan(calls=[{"function": "f"}])]}):
        try:
            preflight_root(invalid, "mod")
        except ValueError:
            pass
        else:
            check("invalid preflight report fails validation", False, invalid)
    position = r"theme\.xwm at ([0-9.]+)s"
    check("rule 3: the same track advances", value_advanced(position, "theme.xwm at 9.9s", "theme.xwm at 10.1s"))
    check("rule 3: a stalled or changed track fails",
          all(not value_advanced(position, "theme.xwm at 1.0s", reply)
              for reply in ("theme.xwm at 1.0s", "theme.xwm at 0.1s", "other.xwm at 2.0s")))
    check("an asset root that is disabled fails",
          not judge_activation(good.replace("1 loose file", "disabled with its plugins"), 0, [], "fnv-tex")[0])

    lean = p.without_own()
    check("rule 4 removal profile: the mod's own plugin and root left out, its masters kept",
          [x.name for x in lean.data_plugins] == ["FalloutNV.esm", "DeadMoney.esm"]
          and lean.root_plugins == ["Shared.esm"] and [r.name for r in lean.roots] == ["fnv-tex", "fnv-a"],
          (lean.data_plugins, lean.root_plugins, lean.roots))
    log = "x\nsave load: load complete: slot 1, cell 'X'\n"
    check("rule 4: a load already counted is still running", load_outcome(log, 1) is None)
    check("rule 4: a new completion line completes the load", load_outcome(log, 0) == "done")
    aborted = load_outcome("save load ABORTED — cannot reload cell 'X': gone\n", 0)
    check("rule 4: an abort names its reason", aborted == "aborted: cannot reload cell 'X': gone", aborted)
    report = ("WARN save load: ModB.esp is not loaded: 2 saved form(s) of it read as absent, 1 reference(s) of it left out\n"
              "WARN save load: Other.esp is not loaded: 1 saved form(s)\n")
    check("rule 4: the removal report lines of the mod's own plugins",
          removal_report(report, ["modb.esp"]) == ["ModB.esp is not loaded: 2 saved form(s) of it read as absent, "
                                                   "1 reference(s) of it left out"], removal_report(report, ["modb.esp"]))

    removed_line = ["ModB.esp is not loaded: 2 saved form(s)"]
    check("rule 4: checked state and a removal report pass", save_rule_record(True, 2, removed_line)["status"] == "pass")
    unchecked = save_rule_record(True, 0, removed_line)
    check("rule 4: no state check is partial", unchecked["status"] == "partial" and "mod.save.check" in unchecked["detail"])
    unreported = save_rule_record(True, 2, [])
    check("rule 4: no removal report is partial", unreported["status"] == "partial" and "removed" in unreported["detail"])
    check("rule 4: a mod with no plugin has nothing to report removed", save_rule_record(False, 1, [])["status"] == "pass")

    def drive(log_per_load: str, checks: list[dict], answer: str = "ok") -> tuple[dict, list[str]]:
        """`run_save_rule` over a stand-in engine that logs `log_per_load` for a queued load."""
        sent: list[str] = []

        class Fake:
            proc = None

            def __init__(self, _engine, _dbg, _args, _work, label, *_rest):
                self.label, self.text = label, ""

            def start(self):
                return None

            def run(self, command, _log_name):
                sent.append(f"{self.label}:{command}")
                if command.startswith("load "):
                    self.text += log_per_load if self.label != "save-3" else log_per_load + removed_log
                    return f"queued load of slot {command[5:]}"
                return f"saved slot {command[5:]}" if command.startswith("save ") else f"dialogue.end: ended {answer}"

            def log(self):
                return self.text

            def stop(self):
                return None

        global EngineSession
        real, EngineSession = EngineSession, Fake
        sleep, time.sleep = time.sleep, lambda _seconds: None
        try:
            with tempfile.TemporaryDirectory() as tmp:
                record = run_save_rule(p, Path("Base.esm"), [], [], [{"cmd": "mod.set", "expect": "ok"}], checks, [],
                                       Path("engine"), Path("dbg"), Path(tmp), False, 1.0)
        finally:
            EngineSession, time.sleep = real, sleep
        return record, sent

    removed_log = "".join(f"save load: {name} is not loaded: 1 saved form(s)\n" for name in p.own)
    restored_log = "save load: restored player pose at (0, 0, 0)\nsave load: load complete: slot 1\n"
    read = [{"cmd": "mod.get", "expect": "ok"}]
    record, sent = drive(restored_log, read)
    check("rule 4: state is set before the first save and read after the reload",
          record["status"] == "pass" and sent.index("save-1:mod.set") < sent.index("save-1:save 1")
          and sent.index("save-2:load 1") < sent.index("save-2:mod.get") and "save-3:mod.get" not in sent, (record, sent))
    check("rule 4: a failed state check fails", drive(restored_log, read, "no")[0]["status"] == "fail")
    record, _ = drive("save load: load complete: slot 1\n", read)
    check("rule 4: a load that restores no player fails",
          record["status"] == "fail" and "without restoring the player" in record["detail"], record)

    rules_pass = {k: {"status": "pass", "detail": ""} for k in RULES}
    rules_part = dict(rules_pass, save={"status": "n/a", "detail": ""})
    check("all rules pass → pass", mod_verdict(rules_pass) == "pass")
    check("an unmeasurable rule → incomplete", mod_verdict(rules_part) == "incomplete")
    check("a failed rule → fail", mod_verdict(dict(rules_part, scenario={"status": "fail"})) == "fail")
    corpus_rows = [{"id": "a", "game": "fnv", "mechanisms": ["R1", "A2"]},
                   {"id": "b", "game": "fnv", "mechanisms": ["R1"]},
                   {"id": "c", "game": "fnv", "mechanisms": ["A2"]}]
    results = [{"id": "a", "verdict": "pass", "rules": rules_pass,
                "profile_activated": True, "observed_mechanisms": ["R1"]},
               {"id": "b", "verdict": "blocked", "rules": dict(rules_pass, activate={"status": "blocked"}),
                "profile_activated": False, "observed_mechanisms": []}]
    components = [{"id": mid, "games": ["fnv"]} for mid in ("R1", "A2")]
    s = summarise(results, corpus_rows, components)["fnv"]
    check("game counts", (s["listed"], s["run"], s["blocked"], s["passed"]) == (3, 2, 1, 1), s)
    check("a mechanism with an uninstalled mod stays open", s["mechanisms"]["A2"]["status"] == "open", s)
    check("a mechanism with a blocked mod stays open", s["mechanisms"]["R1"]["status"] == "open", s)
    check("no mechanism credit without observation",
          s["mechanisms"]["A2"] == {"mods": 2, "measured": 0, "activated": 0, "passed": 0, "status": "open"}, s)
    from contextlib import redirect_stdout
    from io import StringIO

    out = StringIO()
    with redirect_stdout(out):
        print_summary([], {"fnv": s}, partial_selection=True)
    check("selected runs are partial and the denominator includes blocked and absent mods",
          "partial (--mod), ran 2 of 3 listed, 1 blocked; activated 1/3, passed 1/3" in out.getvalue(), out.getvalue())
    split_corpus = [
        {"id": "a", "game": "fnv", "mechanisms": ["S4", "S4.covered"]},
        {"id": "b", "game": "fnv", "mechanisms": ["S4"]},
        {"id": "c", "game": "fnv", "mechanisms": ["S4.uncovered"]},
    ]
    split_catalog = [
        {"id": "S4.covered", "games": ["fnv"]},
        {"id": "S4.uncovered", "games": ["fnv"]},
        {"id": "S4.other_game", "games": ["skyrim"]},
    ]
    split = summarise([dict(results[0], observed_mechanisms=["S4.covered"])], split_corpus, split_catalog)
    rows = split["fnv"]["mechanisms"]
    check("bare declarations include all applicable components once and keep a one-mod result open",
          rows == {
              "S4.covered": {"mods": 2, "measured": 1, "activated": 1, "passed": 1, "status": "open"},
              "S4.uncovered": {"mods": 3, "measured": 0, "activated": 0, "passed": 0, "status": "open"},
          }, rows)
    observed = observed_mechanisms({
        "disabled": False,
        "mechanisms": {"R1": {"count": 1}, "A5": {"count": 0}},
        "not_loaded": {"A2": {"count": 1}},
        "calls": [{"mechanism": "S4.covered", "occurrences": 1}],
    })
    check("observation needs positive evidence from classified content or calls", observed == {"R1", "S4.covered"})
    mod = {"game": "fnv", "mechanisms": ["R1", "S4", "A2"]}
    catalog = [{"id": mid, "games": ["fnv"]} for mid in ("R1", "A2", "S4.covered", "S4.uncovered")]
    partial = activation_rule(True, "loaded", mod, catalog, observed)
    check("activation reports missing observations by declared ID",
          partial == {"status": "partial", "detail": "loaded; no preflight evidence for A2; disposition behavior unverified"},
          partial)
    complete = activation_rule(True, "loaded", mod, catalog, observed | {"A2"})
    check("observing all declarations does not prove disposition behavior",
          mod_verdict(dict(rules_pass, activate=complete)) == "incomplete", complete)
    # #7647 — the runner's harness gaps.
    good_step = {"cmd": "mod.get", "expect": "ok"}
    check("a scenario with no step is invalid", bool(scenario_problems({"summary": "s", "step": []})))
    check("a scenario step without `expect` is invalid", bool(scenario_problems({"summary": "s", "step": [{"cmd": "c"}]})))
    check("a well-formed scenario is valid", scenario_problems({"summary": "s", "step": [good_step]}) == [])
    with tempfile.TemporaryDirectory() as tmp:
        status, why = run_scenario({"summary": "s", "step": []}, Path("engine"), Path("dbg"), [], Path(tmp), False, 1.0)
    check("run_scenario fails a draft with no step before it launches anything",
          status == "fail" and "invalid scenario" in why, (status, why))
    check("a non-zero byro-dbg exit is an error", reply_error(1, "") == "byro-dbg exited 1")
    check("an engine error reply is an error", reply_error(0, "Connected.\nError: no entity named 'X'\n") == "Error: no entity named 'X'")
    check("a clean reply is not an error", reply_error(0, "Connecting to ByroRedux at 127.0.0.1:1...\nConnected.\n") is None)

    class Replies:
        """A session whose answer quotes the expected text inside an error reply."""
        def __init__(self, error):
            self.last_error = error

        def run(self, _command, _log_name):
            return "Error: no entity named 'Arghus3DNPC'"

    with tempfile.TemporaryDirectory() as tmp:
        quoted = run_steps(Replies("Error: no entity named 'Arghus3DNPC'"), [{"cmd": "find", "expect": "Arghus3DNPC"}],
                           Path(tmp), "step")
        plain = run_steps(Replies(None), [{"cmd": "find", "expect": "Arghus3DNPC"}], Path(tmp), "step")
    check("an error reply that quotes the expected text fails the step", quoted is not None and "Error:" in quoted, quoted)
    check("the same text without an error reply passes", plain is None, plain)
    def play(start_error, host: bool, answer: str, error: str | None = None, steps=None) -> tuple[str, str]:
        """`run_scenario` over a stand-in engine session (#7648)."""
        class Fake:
            host_problem = host

            def __init__(self, *_args):
                self.last_error = None

            def start(self):
                return start_error

            def run(self, _command, _log_name):
                self.last_error = error
                return answer

            def stop(self):
                return None

        global EngineSession
        real, EngineSession = EngineSession, Fake
        try:
            with tempfile.TemporaryDirectory() as tmp:
                scenario = {"summary": "s", "step": steps or [{"cmd": "mod.get", "expect": "ok"}]}
                return run_scenario(scenario, Path("engine"), Path("dbg"), [], Path(tmp), False, 1.0)
        finally:
            EngineSession = real

    check("rule 3: an answer holding the expected text passes", play(None, False, "state ok")[0] == "pass")
    check("rule 3: an answer without it fails", play(None, False, "state no")[0] == "fail")
    check("rule 3: an error reply fails even when it quotes the text", play(None, False, "ok", "Error: ok")[0] == "fail")
    check("rule 3: an engine that did not start fails", play("engine exited 101", False, "")[0] == "fail")
    check("rule 3: a host that cannot run the engine is skipped, not failed",
          play("--headless needs xvfb-run", True, "")[0] == "skipped")
    check("no Vulkan device is a host problem", host_problem_in("ERROR byroredux: No Vulkan-capable GPU found\n"))
    check("another engine failure is not", not host_problem_in("thread 'main' panicked at cell_loader"))
    check("all-blocked results measured nothing", nothing_measured([{"verdict": "blocked"}, {"verdict": "blocked"}]))
    check("one measured mod is a measurement", not nothing_measured([{"verdict": "blocked"}, {"verdict": "incomplete"}]))
    with tempfile.TemporaryDirectory() as tmp:
        older, newer = Path(tmp) / "release", Path(tmp) / "debug"
        for binary, stamp in ((older, 1_000_000), (newer, 2_000_000)):
            binary.write_bytes(b"")
            binary.chmod(0o755)
            os.utime(binary, (stamp, stamp))
        check("the newer build wins over the preferred one", newest_executable([older, newer]) == newer)
        check("no executable is none", newest_executable([Path(tmp) / "absent"]) is None)
        corpus_copy = Path(tmp) / "corpus.toml"
        corpus_copy.write_text("[[mod]]\n")
        stamped = provenance(newer, corpus_copy, Path(tmp), ["--gate"])
    check("results carry the engine, corpus, catalog and flags",
          stamped["engine"] == str(newer) and stamped["corpus_sha256"] == hashlib.sha256(b"[[mod]]\n").hexdigest()
          and stamped["argv"] == ["--gate"] and len(stamped["catalog_sha256"]) == 64 and "repo_head" in stamped, stamped)
    print("lmc-conformance self-test:", "PASS" if ok else "FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
