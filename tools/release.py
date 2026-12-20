#!/usr/bin/env python3
"""Prepares, builds and publishes a Darxen release.

    tools/release.py prepare [--bump patch|minor|major | --version X.Y.Z]
    tools/release.py build [web android linux site]
    tools/release.py publish [--dry-run] [--only STEP…] [--redo STEP…]

prepare
    Bumps app/pubspec.yaml's `version: <name>+N` (the name by --bump, patch
    by default; N always by one), drafts the release notes, opens them in
    $VISUAL / $EDITOR, writes them where each platform wants them, commits
    "Release <name>", then runs `build`.

    The draft starts from the commits since the last `v*` tag and the
    roadmap items shipped since (ROADMAPPED.md). If the `claude` CLI is on
    PATH (and --no-claude isn't given), it rewrites them into release notes
    first. The draft is kept in target/darxen-release/, so an aborted prepare picks
    it up again.

    The notes go to:
      docs/releases/<name>.md                       desktop: GitHub release, update feed
      fastlane/metadata/android/en-US/changelogs/
        <N*10>.txt                                  Play, phone bundle (500 chars)
        <N*10+1>.txt                                Play, auto bundle (500 chars)

build
    Builds what publish ships, from HEAD, for testing first:
      web      tools/build-web.sh → app/build/web (try it with
               `node web/cloudflare/dev_server.mjs`)
      android  the phone and auto app bundles, then `install` if a phone is
               on adb
      install  installs the auto bundle on the one phone on adb (not run by
               default; `android` offers it). With bundletool ($BUNDLETOOL,
               a jar or a command, else `bundletool` on PATH) it's the very
               bundle that goes to Play, cut to the phone's APKs and signed
               with the upload key; without it, an arm64 APK is built. A
               phone with a build signed by another key (the debug key) has
               to lose the app and its data first: it asks
      linux    the Linux desktop app (the CI builds the published one)
      site     node web/site/check.mjs (darxen.org has no build)
    Each build is stamped with HEAD in target/darxen-release/<name>.json; publish
    refuses web and android builds of another commit.

publish
    In order, stopping at the first failure:
      push     git push origin HEAD:main
      site     darxen.org (web/site → the darxen-site Pages project)
      app      app.darxen.org (app/build/web + web/cloudflare's functions)
      play     both bundles to Play's internal testing track (fastlane,
               without rebuilding them)
      tag      tag v<name> and push it: the desktop release workflow builds
               the Linux and Windows apps and publishes them
    Steps done are recorded in the stamp, so running publish again resumes
    after a failure. --redo STEP runs one again; --only STEP… runs just
    those. --dry-run prints the commands. Promoting the phone build to open
    testing stays a separate step: `bundle exec fastlane android open_testing`.

Needs Python 3.11+, git, flutter, node/npx (wrangler) and bundle (fastlane).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APP = ROOT / "app"
PUBSPEC = APP / "pubspec.yaml"
DESKTOP_NOTES = ROOT / "docs/releases"
CHANGELOGS = ROOT / "fastlane/metadata/android/en-US/changelogs"
STATE = ROOT / "target/darxen-release"
PLAY_LIMIT = 500
SECTIONS = ("desktop", "phone", "auto")
BUILDS = ("web", "android", "linux", "site")
EXTRA_BUILDS = ("install",)
PACKAGE = "org.darxen.darxen"
PUBLISH_STEPS = ("push", "site", "app", "play", "tag")
BRANCH = "main"


# ── small helpers ─────────────────────────────────────────────────────────


def die(msg: str) -> None:
    print(f"release: {msg}", file=sys.stderr)
    sys.exit(1)


def say(msg: str) -> None:
    print(f"\n\033[1m==> {msg}\033[0m", flush=True)


def run(cmd: list[str], cwd: Path = ROOT, dry: bool = False, **kw) -> None:
    where = "" if cwd == ROOT else f"(cd {cwd.relative_to(ROOT)}) "
    print(f"  $ {where}{shlex.join(cmd)}", flush=True)
    if dry:
        return
    r = subprocess.run(cmd, cwd=cwd, **kw)
    if r.returncode != 0:
        die(f"`{shlex.join(cmd)}` failed ({r.returncode})")


def out(cmd: list[str], cwd: Path = ROOT, check: bool = True) -> str:
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if check and r.returncode != 0:
        die(f"`{shlex.join(cmd)}` failed: {r.stderr.strip()}")
    return r.stdout.strip()


def ask(question: str, default: bool = True) -> bool:
    hint = "[Y/n]" if default else "[y/N]"
    try:
        a = input(f"{question} {hint} ").strip().lower()
    except EOFError:
        return default
    return default if not a else a.startswith("y")


def head() -> str:
    return out(["git", "rev-parse", "HEAD"])


def short(sha: str) -> str:
    return sha[:7]


def dirty() -> list[str]:
    return [l for l in out(["git", "status", "--porcelain"]).splitlines() if l]


# ── versions ──────────────────────────────────────────────────────────────


@dataclass(frozen=True)
class Version:
    name: str  # 0.1.2
    build: int  # pubspec's +N

    @property
    def phone(self) -> int:
        return self.build * 10

    @property
    def auto(self) -> int:
        return self.build * 10 + 1

    @property
    def tag(self) -> str:
        return f"v{self.name}"

    def __str__(self) -> str:
        return f"{self.name}+{self.build}"


VERSION_RE = re.compile(r"^version:[ \t]*(\d+\.\d+\.\d+)\+(\d+)[ \t]*$", re.M)


def read_version() -> Version:
    m = VERSION_RE.search(PUBSPEC.read_text())
    if not m:
        die(f"{PUBSPEC.relative_to(ROOT)} has no `version: X.Y.Z+N`")
    return Version(m.group(1), int(m.group(2)))


def write_version(v: Version) -> None:
    text = PUBSPEC.read_text()
    PUBSPEC.write_text(VERSION_RE.sub(f"version: {v}", text, count=1))


def bumped(cur: Version, how: str, explicit: str | None) -> Version:
    if explicit:
        if not re.fullmatch(r"\d+\.\d+\.\d+", explicit):
            die(f"--version {explicit}: want X.Y.Z")
        name = explicit
    else:
        major, minor, patch = map(int, cur.name.split("."))
        name = {
            "major": f"{major + 1}.0.0",
            "minor": f"{major}.{minor + 1}.0",
            "patch": f"{major}.{minor}.{patch + 1}",
        }[how]
    if tuple(map(int, name.split("."))) <= tuple(map(int, cur.name.split("."))):
        die(f"{name} isn't newer than {cur.name}: Velopack needs a growing version")
    return Version(name, cur.build + 1)


def last_tag() -> str | None:
    tags = out(["git", "tag", "--list", "v*", "--sort=-v:refname"]).splitlines()
    return tags[0] if tags else None


def notes_paths(v: Version) -> dict[str, Path]:
    return {
        "desktop": DESKTOP_NOTES / f"{v.name}.md",
        "phone": CHANGELOGS / f"{v.phone}.txt",
        "auto": CHANGELOGS / f"{v.auto}.txt",
    }


# ── state (target/darxen-release/<name>.json) ─────────────────────────────────────


def state_path(v: Version) -> Path:
    return STATE / f"{v.name}.json"


def load_state(v: Version) -> dict:
    p = state_path(v)
    return json.loads(p.read_text()) if p.exists() else {"builds": {}, "published": {}}


def save_state(v: Version, st: dict) -> None:
    STATE.mkdir(parents=True, exist_ok=True)
    state_path(v).write_text(json.dumps(st, indent=2) + "\n")


def now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


# ── release notes ─────────────────────────────────────────────────────────

SECTION_HELP = {
    "desktop": "{path}: the GitHub release and the desktop update feed. A few plain lines.",
    "phone": "{path}: Play, phone bundle. At most 500 characters.",
    "auto": "{path}: Play, auto bundle (internal testing shows these). Usually the\n"
    "# phone notes plus any Android Auto line. At most 500 characters.",
}


def commits_since(tag: str | None) -> list[tuple[str, str, str]]:
    """(short sha, subject, body) of each commit since `tag`, oldest first,
    leaving out commits that only touch the roadmaps."""
    rng = f"{tag}..HEAD" if tag else "HEAD"
    raw = out(["git", "log", "--reverse", "--format=%h%x1f%s%x1f%b%x1e", rng])
    result = []
    for rec in raw.split("\x1e"):
        rec = rec.strip()
        if not rec:
            continue
        sha, subject, body = (rec.split("\x1f") + ["", ""])[:3]
        files = out(["git", "show", "--format=", "--name-only", sha]).split()
        if files and all(f in ("ROADMAP.md", "ROADMAPPED.md") for f in files):
            continue
        body = "\n".join(
            l for l in body.strip().splitlines() if not l.startswith("Co-Authored-By:")
        ).strip()
        result.append((sha, subject, body))
    return result


def shipped_items(tag: str | None) -> str:
    """The headings and goals of the roadmap items moved to ROADMAPPED.md
    since `tag`: a user-facing summary of what each change does."""
    if not tag:
        return ""
    diff = out(["git", "diff", f"{tag}..HEAD", "--", "ROADMAPPED.md"])
    keep = []
    for line in diff.splitlines():
        if not line.startswith("+") or line.startswith("+++"):
            continue
        line = line[1:]
        if line.startswith("## ") or line.startswith("**Goal"):
            keep.append(line)
    return "\n".join(keep)


def previous_notes(cur: Version) -> str:
    """The last release's notes, as examples of the house style."""
    parts = []
    for section, path in notes_paths(cur).items():
        if path.exists():
            parts.append(f"=== {section} ===\n{path.read_text().strip()}\n")
    return "\n".join(parts)


CLAUDE_PROMPT = """\
Write the release notes for Darxen {name}, a NEXRAD weather radar viewer \
for Android (phone and Android Auto), Linux, Windows and the web.

Below are the commits since the last release, the roadmap items shipped since \
(their headings and goals), and the last release's notes as a style example.

Write three sections, in exactly this form and nothing else (no preamble, no \
code fences):

=== desktop ===
<notes>
=== phone ===
<notes>
=== auto ===
<notes>

- desktop: the Linux and Windows apps' notes, shown on the GitHub release and \
in the in-app updater. A short plain lead line is optional, then "- " bullets.
- phone: Google Play notes for the phone app, "• " bullets, at most {limit} \
characters in all (count them). Pick what users notice most; drop the rest.
- auto: the phone notes plus any Android Auto change as a last bullet; also \
at most {limit} characters.
- Write for radar users, not developers: what they can now do or see. Leave \
out internal work (tests, CI, refactors, build tooling, roadmap edits, dev \
servers). Merge related commits into one line. Plain words, no hype, no \
exclamation marks, no emoji.
- Write each section for its own platform: defaults and controls can \
differ between desktop and phone, so follow what the commits say for each.
- Only include what this version actually changed, and say nothing about \
features that aren't in it. If a commit is unclear, leave it out.

Commits since {since}:
{commits}

Roadmap items shipped since {since}:
{shipped}

Last release's notes:
{previous}
"""


def claude_draft(v: Version, tag: str | None, commits, model: str | None) -> str | None:
    log = "\n\n".join(
        f"* {subject}\n{body[:1500]}" if body else f"* {subject}"
        for _, subject, body in commits
    )
    prompt = CLAUDE_PROMPT.format(
        name=v.name,
        limit=PLAY_LIMIT,
        since=tag or "the beginning",
        commits=log or "(none)",
        shipped=shipped_items(tag) or "(none)",
        previous=previous_notes(read_version()) or "(none)",
    )
    cmd = ["claude", "-p", "--tools", "", "--no-session-persistence"]
    if model:
        cmd += ["--model", model]
    say(f"Asking claude to draft the notes ({len(commits)} commits)")
    try:
        r = subprocess.run(cmd, input=prompt, capture_output=True, text=True, timeout=600)
    except (OSError, subprocess.TimeoutExpired) as e:
        print(f"  claude failed ({e}); starting from the commits instead")
        return None
    if r.returncode != 0:
        print(f"  claude failed: {r.stderr.strip()[:500]}; starting from the commits instead")
        return None
    parsed = parse_sections(r.stdout)
    if not all(parsed.get(s) for s in SECTIONS):
        print("  claude's answer didn't have the three sections; starting from the commits")
        return None
    return r.stdout


def parse_sections(text: str) -> dict[str, str]:
    sections: dict[str, list[str]] = {}
    current = None
    for line in text.splitlines():
        m = re.fullmatch(r"\s*===\s*(\w+)\s*===\s*", line)
        if m:
            current = m.group(1).lower()
            sections[current] = []
        elif line.startswith("#"):
            continue
        elif current:
            sections[current].append(line)
    return {k: "\n".join(v).strip() for k, v in sections.items()}


def draft_text(v: Version, tag: str | None, commits, body: dict[str, str] | None) -> str:
    paths = notes_paths(v)
    lines = [
        f"# Release notes for Darxen {v.name} (pubspec {v}).",
        "# Edit, save and quit. Lines starting with '#' are dropped.",
        "# Empty every section to abort.",
        "#",
        f"# Commits since {tag or 'the beginning'}:",
    ]
    lines += [f"#   {sha} {subject}" for sha, subject, _ in commits] or ["#   (none)"]
    for s in SECTIONS:
        lines += ["", f"=== {s} ===", "# " + SECTION_HELP[s].format(path=paths[s].relative_to(ROOT))]
        if body and body.get(s):
            lines.append(body[s])
        elif s == "desktop":
            lines += [f"- {subject}" for _, subject, _ in commits]
        else:
            lines += [f"• {subject}" for _, subject, _ in commits]
    return "\n".join(lines) + "\n"


def edit(path: Path) -> None:
    editor = os.environ.get("VISUAL") or os.environ.get("EDITOR") or "vi"
    r = subprocess.run(shlex.split(editor) + [str(path)])
    if r.returncode != 0:
        die(f"{editor} exited with {r.returncode}; the draft is kept at {path}")


def check_notes(notes: dict[str, str]) -> list[str]:
    problems = []
    for s in SECTIONS:
        text = notes.get(s, "")
        if not text:
            problems.append(f"{s}: empty")
        elif s != "desktop" and len(text) > PLAY_LIMIT:
            problems.append(f"{s}: {len(text)} characters, Play allows {PLAY_LIMIT}")
    for s in notes:
        if s not in SECTIONS:
            problems.append(f"unknown section `=== {s} ===`")
    return problems


def write_notes(notes_draft: Path) -> dict[str, str]:
    while True:
        edit(notes_draft)
        notes = parse_sections(notes_draft.read_text())
        if not any(notes.get(s) for s in SECTIONS):
            die(f"every section is empty: aborted (the draft is kept at {notes_draft})")
        problems = check_notes(notes)
        for s in SECTIONS:
            if notes.get(s) and s != "desktop":
                print(f"  {s}: {len(notes[s])}/{PLAY_LIMIT} characters")
        if not problems:
            return notes
        print("  " + "\n  ".join(problems))
        if not ask("Edit again?"):
            die(f"aborted; the draft is kept at {notes_draft}")


# ── prepare ───────────────────────────────────────────────────────────────


def cmd_prepare(a: argparse.Namespace) -> None:
    cur = read_version()
    tag = last_tag()
    if tag and tag != cur.tag:
        die(
            f"pubspec is at {cur.name} but the last tag is {tag}: is {cur.name} "
            f"already prepared? Run `{sys.argv[0]} build` and `publish` for it, "
            "or fix pubspec.yaml"
        )
    if out(["git", "branch", "--show-current"]) != BRANCH:
        print(f"warning: not on {BRANCH}")
    if (d := dirty()) and not a.allow_dirty:
        die("the working tree has changes (--allow-dirty to go on anyway):\n  " + "\n  ".join(d))

    new = bumped(cur, a.bump, a.version)
    if out(["git", "tag", "--list", new.tag]):
        die(f"tag {new.tag} already exists")
    paths = notes_paths(new)
    for p in paths.values():
        if p.exists():
            die(f"{p.relative_to(ROOT)} already exists")

    commits = commits_since(tag)
    say(f"Darxen {cur} → {new}: {len(commits)} commits since {tag or 'the beginning'}")

    STATE.mkdir(parents=True, exist_ok=True)
    notes_draft = STATE / f"notes-{new.name}.txt"
    if notes_draft.exists() and ask(f"Pick up the earlier draft ({notes_draft.relative_to(ROOT)})?"):
        pass
    else:
        body = None
        if not a.no_claude and shutil.which("claude"):
            raw = claude_draft(new, tag, commits, a.model)
            body = parse_sections(raw) if raw else None
        notes_draft.write_text(draft_text(new, tag, commits, body))

    notes = write_notes(notes_draft)

    say("Writing the version and notes")
    write_version(new)
    for s, p in paths.items():
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(notes[s] + "\n")
        print(f"  {p.relative_to(ROOT)}")
    print(f"  {PUBSPEC.relative_to(ROOT)}: version: {new}")

    files = [str(PUBSPEC.relative_to(ROOT))] + [str(p.relative_to(ROOT)) for p in paths.values()]
    if a.no_commit or not ask(f'Commit "Release {new.name}"?'):
        print("Not committed. Commit before `build`: the builds carry the commit.")
        return
    run(["git", "add", "--", *files])
    run(["git", "commit", "-m", f"Release {new.name}", "--", *files])
    notes_draft.unlink(missing_ok=True)

    if a.no_build:
        print(f"Next: {sys.argv[0]} build, then {sys.argv[0]} publish")
        return
    build(new, list(BUILDS))


# ── build ─────────────────────────────────────────────────────────────────


def adb_device() -> str | None:
    if not shutil.which("adb"):
        return None
    lines = out(["adb", "devices"], check=False).splitlines()[1:]
    devices = [l.split()[0] for l in lines if l.strip().endswith("device")]
    return devices[0] if len(devices) == 1 else None


def bundletool() -> list[str] | None:
    tool = os.environ.get("BUNDLETOOL") or shutil.which("bundletool")
    if not tool:
        return None
    return ["java", "-jar", tool] if tool.endswith(".jar") else [tool]


def key_properties() -> dict[str, str]:
    props = {}
    for line in (APP / "android/key.properties").read_text().splitlines():
        if "=" in line and not line.lstrip().startswith("#"):
            k, v = line.split("=", 1)
            props[k.strip()] = v.strip()
    return props


def bundle_apks(tool: list[str], device: str, aab: Path) -> Path | None:
    """Cuts `aab` to the APKs `device` would get from Play, signed with the
    upload key (the passwords go through 0600 files, not the command line)."""
    try:
        k = key_properties()
        ks, alias, store_pw, key_pw = k["storeFile"], k["keyAlias"], k["storePassword"], k["keyPassword"]
    except (OSError, KeyError) as e:
        print(f"  warning: can't read the upload key from app/android/key.properties ({e})")
        return None
    apks = STATE / "auto.apks"
    with tempfile.TemporaryDirectory() as tmp:
        files = {}
        for name, pw in (("store", store_pw), ("key", key_pw)):
            f = Path(tmp) / name
            f.touch(mode=0o600)
            f.write_text(pw)
            files[name] = f
        cmd = tool + ["build-apks", f"--bundle={aab}", f"--output={apks}", "--overwrite",
                      "--connected-device", f"--device-id={device}",
                      f"--ks={Path(ks).expanduser()}", f"--ks-key-alias={alias}",
                      f"--ks-pass=file:{files['store']}", f"--key-pass=file:{files['key']}"]
        print(f"  $ {shlex.join(cmd)}", flush=True)
        if subprocess.run(cmd).returncode != 0:
            print("  warning: bundletool build-apks failed")
            return None
    return apks


def install_apk(device: str, apk: Path, cmd: list[str] | None = None) -> bool:
    """Installs `apk` (or runs `cmd`, which installs), offering to uninstall
    a build signed by another key (a debug build) first. False, after a
    warning, if it isn't installed: the build goes on."""
    cmd = cmd or ["adb", "-s", device, "install", "-r", str(apk)]
    print(f"  $ {shlex.join(cmd)}", flush=True)
    r = subprocess.run(cmd, capture_output=True, text=True)
    print((r.stdout + r.stderr).strip())
    if r.returncode == 0:
        return True
    if "INSTALL_FAILED_UPDATE_INCOMPATIBLE" in r.stdout + r.stderr:
        print(f"  The phone's {PACKAGE} is signed with another key (a debug build?).")
        if ask(f"Uninstall it from {device}, losing its data, and install the release?", default=False):
            subprocess.run(["adb", "-s", device, "uninstall", PACKAGE])
            print(f"  $ {shlex.join(cmd)}", flush=True)
            if subprocess.run(cmd).returncode == 0:
                return True
    print(f"  warning: not installed on {device}")
    return False


def build(v: Version, targets: list[str]) -> None:
    if dirty():
        print("warning: the working tree has changes; the builds will say "
              f"{short(head())} but include them")
    sha = head()
    commit_define = f"--dart-define=DARXEN_COMMIT={short(sha)}"
    st = load_state(v)
    hints = []

    if "site" in targets:
        say("darxen.org: checking web/site")
        run(["node", "web/site/check.mjs"])
        st["builds"]["site"] = {"commit": sha, "at": now()}
        save_state(v, st)

    if "web" in targets:
        say("app.darxen.org: building the web app")
        run(["tools/build-web.sh"])
        st["builds"]["web"] = {"commit": sha, "at": now()}
        save_state(v, st)
        hints.append("web:      node web/cloudflare/dev_server.mjs  (serves app/build/web)")

    if "android" in targets:
        say("Android: building the phone and auto bundles")
        for flavor in ("phone", "auto"):
            run(["flutter", "build", "appbundle", "--release", "--flavor", flavor, commit_define], cwd=APP)
        st["builds"]["android"] = {"commit": sha, "at": now()}
        save_state(v, st)
        hints.append("android:  app/build/app/outputs/bundle/{phone,auto}Release/*.aab")
        if "install" not in targets and (device := adb_device()):
            if ask(f"Install the auto build on {device}?"):
                targets = [*targets, "install"]

    if "install" in targets:
        aab = APP / "build/app/outputs/bundle/autoRelease/app-auto-release.aab"
        built = st["builds"].get("android", {}).get("commit") == sha and aab.exists()
        tool = bundletool()
        if not (device := adb_device()):
            say("Android: installing")
            print("  warning: not one phone on adb; skipped")
            hints.append("install:  skipped (no phone)")
        elif tool and built:
            say("Android: installing the auto bundle")
            apks = bundle_apks(tool, device, aab)
            ok = bool(apks) and install_apk(device, aab, tool + ["install-apks", f"--apks={apks}",
                                                                 f"--device-id={device}"])
            hints.append(f"install:  {'installed on' if ok else 'NOT installed on'} {device} (the bundle)")
        else:
            say("Android: building the auto APK and installing it")
            if not tool:
                print("  (no bundletool, so an APK instead of the bundle: get bundletool-all-*.jar")
                print("   from github.com/google/bundletool/releases and set BUNDLETOOL to it)")
            elif not built:
                print(f"  (the auto bundle isn't built at {short(sha)}: `build android` first to install it)")
            run(["flutter", "build", "apk", "--release", "--flavor", "auto",
                 "--target-platform", "android-arm64", commit_define], cwd=APP)
            ok = install_apk(device, APP / "build/app/outputs/flutter-apk/app-auto-release.apk")
            hints.append(f"install:  {'installed on' if ok else 'NOT installed on'} {device} (an APK)")

    if "linux" in targets:
        say("Linux: building the desktop app")
        run(["flutter", "build", "linux", "--release", commit_define], cwd=APP)
        st["builds"]["linux"] = {"commit": sha, "at": now()}
        save_state(v, st)
        bundles = sorted(APP.glob("build/linux/x64/*/release/bundle/darxen"))
        exe = bundles[0].relative_to(ROOT) if bundles else "app/build/linux/x64/…/release/bundle/darxen"
        hints.append(f"linux:    {exe}")

    say(f"Built Darxen {v} at {short(sha)}")
    for h in hints:
        print(f"  {h}")
    print(f"Once they look right: {sys.argv[0]} publish")


def cmd_build(a: argparse.Namespace) -> None:
    targets = a.targets or list(BUILDS)
    for t in targets:
        if t not in BUILDS + EXTRA_BUILDS:
            die(f"unknown build `{t}` (one of {', '.join(BUILDS + EXTRA_BUILDS)})")
    build(read_version(), targets)


# ── publish ───────────────────────────────────────────────────────────────


def cmd_publish(a: argparse.Namespace) -> None:
    v = read_version()
    sha = head()
    st = load_state(v)
    done = st.setdefault("published", {})

    for s in a.only + a.redo:
        if s not in PUBLISH_STEPS:
            die(f"unknown step `{s}` (one of {', '.join(PUBLISH_STEPS)})")
    steps = [s for s in PUBLISH_STEPS if not a.only or s in a.only]
    todo = [s for s in steps if s not in done or s in a.redo]

    # Checks that hold for every step.
    problems = []
    if (d := dirty()) and not a.allow_dirty:
        problems.append("the working tree has changes (--allow-dirty to go on anyway):\n    "
                        + "\n    ".join(d))
    if out(["git", "branch", "--show-current"]) != BRANCH:
        problems.append(f"not on {BRANCH}")
    for s, p in notes_paths(v).items():
        if not p.exists():
            problems.append(f"{p.relative_to(ROOT)} is missing: run prepare")
    for s, p in notes_paths(v).items():
        if s != "desktop" and p.exists() and len(p.read_text().strip()) > PLAY_LIMIT:
            problems.append(f"{p.relative_to(ROOT)} is over {PLAY_LIMIT} characters")
    if out(["git", "tag", "--list", v.tag]) and out(["git", "rev-list", "-n1", v.tag]) != sha:
        problems.append(f"tag {v.tag} exists on another commit")

    # Checks for the steps to run.
    for step, build_name in (("app", "web"), ("play", "android")):
        if step in todo:
            b = st["builds"].get(build_name)
            if not b:
                problems.append(f"{step}: no {build_name} build: run `{sys.argv[0]} build {build_name}`")
            elif b["commit"] != sha:
                problems.append(f"{step}: the {build_name} build is of {short(b['commit'])}, not HEAD "
                                f"({short(sha)}): run `{sys.argv[0]} build {build_name}`")
    if "play" in todo:
        if not (APP / "android/key.properties").exists():
            problems.append("play: app/android/key.properties is missing")
        key = Path(os.environ.get("DARXEN_PLAY_KEY", Path.home() / ".android/darxen-fastlane.json"))
        if not key.exists():
            problems.append(f"play: the Play service account key {key} is missing")
    if "tag" in todo and out(["git", "ls-remote", "--tags", "origin", f"refs/tags/{v.tag}"], check=False):
        problems.append(f"tag: {v.tag} is already on origin")
    if problems and not a.dry_run:
        die("can't publish:\n  " + "\n  ".join(problems))
    for p in problems:
        print(f"warning: {p}")

    say(f"Publishing Darxen {v} ({short(sha)})")
    for s in steps:
        mark = "done " if s not in todo else "     "
        print(f"  {mark}{s:5}  {PUBLISH_HELP[s].format(v=v)}")
    if not todo:
        print("Nothing left to do (--redo STEP to run one again).")
        return
    if not a.dry_run and not a.yes and not ask("Go?", default=False):
        die("not published")

    deploy = ["npx", "wrangler", "pages", "deploy", f"--branch={BRANCH}",
              f"--commit-hash={sha}", f"--commit-message=Release {v.name}"]
    actions = {
        "push": lambda: run(["git", "push", "origin", f"HEAD:{BRANCH}"], dry=a.dry_run),
        "site": lambda: (run(["node", "web/site/check.mjs"], dry=a.dry_run),
                         run(deploy, cwd=ROOT / "web/site", dry=a.dry_run)),
        "app": lambda: run(deploy, cwd=ROOT / "web/cloudflare", dry=a.dry_run),
        "play": lambda: run(["bundle", "exec", "fastlane", "android", "internal", "skip_build:true"]
                            + (["validate:true"] if a.validate else []), dry=a.dry_run),
        "tag": lambda: (
            None if out(["git", "tag", "--list", v.tag])
            else run(["git", "tag", "-a", v.tag, "-m", f"Darxen {v.name}"], dry=a.dry_run),
            run(["git", "push", "origin", f"refs/tags/{v.tag}"], dry=a.dry_run),
        ),
    }
    for s in todo:
        say(f"{s}: {PUBLISH_HELP[s].format(v=v)}")
        actions[s]()
        if not a.dry_run and not (s == "play" and a.validate):
            done[s] = {"commit": sha, "at": now()}
            save_state(v, st)

    say(f"Darxen {v.name} is out" if not a.dry_run else "Dry run: nothing was run")
    if "tag" in todo:
        print("  The desktop release workflow is building the Linux and Windows apps:")
        print("    gh run watch $(gh run list --workflow desktop-release.yml -L1 --json databaseId -q '.[0].databaseId')")
    if "play" in todo:
        print("  Once internal testing looks right: bundle exec fastlane android open_testing")


PUBLISH_HELP = {
    "push": f"push HEAD to origin/{BRANCH}",
    "site": "deploy darxen.org (web/site)",
    "app": "deploy app.darxen.org (app/build/web)",
    "play": "upload the phone and auto bundles to Play internal testing",
    "tag": "push tag {v.tag}: the desktop release workflow publishes the Linux and Windows apps",
}


# ── main ──────────────────────────────────────────────────────────────────


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0],
                                formatter_class=argparse.RawDescriptionHelpFormatter,
                                epilog="See the top of tools/release.py for the details.")
    sub = p.add_subparsers(dest="cmd", required=True)

    pp = sub.add_parser("prepare", help="bump the version, write the notes, commit, build")
    g = pp.add_mutually_exclusive_group()
    g.add_argument("--bump", choices=("patch", "minor", "major"), default="patch")
    g.add_argument("--version", help="the new version name, X.Y.Z")
    pp.add_argument("--no-claude", action="store_true", help="draft from the commits alone")
    pp.add_argument("--model", help="the model claude drafts with")
    pp.add_argument("--no-commit", action="store_true", help="write the files, don't commit or build")
    pp.add_argument("--no-build", action="store_true", help="commit, but don't build")
    pp.add_argument("--allow-dirty", action="store_true", help="go on with uncommitted changes")
    pp.set_defaults(func=cmd_prepare)

    pb = sub.add_parser("build", help="build for testing: web, android, install, linux, site")
    pb.add_argument("targets", nargs="*", metavar="TARGET", help=f"any of {', '.join(BUILDS + EXTRA_BUILDS)} (all but install by default)")
    pb.set_defaults(func=cmd_build)

    pu = sub.add_parser("publish", help="push, deploy the sites, upload to Play, tag")
    pu.add_argument("--only", nargs="+", default=[], metavar="STEP", help=f"any of {', '.join(PUBLISH_STEPS)}")
    pu.add_argument("--redo", nargs="+", default=[], metavar="STEP", help="run steps already done again")
    pu.add_argument("--dry-run", action="store_true", help="print the commands, run nothing")
    pu.add_argument("--validate", action="store_true", help="have Play check the upload without publishing it")
    pu.add_argument("--allow-dirty", action="store_true", help="publish with uncommitted changes")
    pu.add_argument("--yes", "-y", action="store_true", help="don't ask before publishing")
    pu.set_defaults(func=cmd_publish)

    a = p.parse_args()
    os.chdir(ROOT)
    a.func(a)


if __name__ == "__main__":
    main()
