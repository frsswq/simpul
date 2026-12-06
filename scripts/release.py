#!/usr/bin/env python3
"""Automated semver calculation, Cargo version sync, release notes, and tagging for Simpul.

Usage:
  scripts/release.py next  [--bump auto|patch|minor|major] [--version X.Y.Z] [--json]
  scripts/release.py notes [--tag vX.Y.Z] [--from-tag vA.B.C] [--out FILE]
  scripts/release.py cut   [--bump auto|patch|minor|major] [--version X.Y.Z] [--dry-run] [--no-push]
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SEMVER_RE = re.compile(r"^v?(\d+)\.(\d+)\.(\d+)$")
CONVENTIONAL_RE = re.compile(
    r"^(?P<type>[a-zA-Z]+)(?:\((?P<scope>[^)]+)\))?(?P<breaking>!)?:\s*(?P<desc>.+)$"
)
BREAKING_BODY_RE = re.compile(r"^BREAKING[ -]CHANGE:", re.MULTILINE)


@dataclass(frozen=True, order=True)
class SemVer:
    major: int
    minor: int
    patch: int

    def __str__(self) -> str:
        return f"{self.major}.{self.minor}.{self.patch}"

    @property
    def tag(self) -> str:
        return f"v{self}"

    @classmethod
    def parse(cls, raw: str) -> SemVer | None:
        m = SEMVER_RE.match(raw.strip())
        if not m:
            return None
        return cls(int(m.group(1)), int(m.group(2)), int(m.group(3)))


@dataclass(frozen=True)
class CommitInfo:
    sha: str
    short_sha: str
    subject: str
    body: str


@dataclass(frozen=True)
class ReleasePlan:
    cargo_version: SemVer
    latest_tag: str | None
    next_version: SemVer
    bump_applied: str
    reason: str
    commit_count: int
    needs_bump_commit: bool


def run_git(args: list[str], *, check: bool = True) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["git", "-C", str(ROOT), *args],
        capture_output=True,
        text=True,
        check=check,
    )


def read_workspace_version() -> SemVer:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    in_ws_pkg = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_ws_pkg = stripped == "[workspace.package]"
            continue
        if in_ws_pkg:
            m = re.match(r'^version\s*=\s*"([^"]+)"', stripped)
            if m:
                parsed = SemVer.parse(m.group(1))
                if parsed is None:
                    raise SystemExit(
                        f"Invalid [workspace.package] version in Cargo.toml: {m.group(1)}"
                    )
                return parsed
    raise SystemExit("Could not find [workspace.package] version in Cargo.toml")


def read_workspace_member_names() -> list[str]:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r"members\s*=\s*\[(.*?)\]", text, re.DOTALL)
    if not m:
        raise SystemExit("Could not find workspace members in Cargo.toml")
    member_paths = re.findall(r'"([^"]+)"', m.group(1))
    names: list[str] = []
    for rel in member_paths:
        manifest = ROOT / rel / "Cargo.toml"
        if not manifest.is_file():
            continue
        in_pkg = False
        for line in manifest.read_text(encoding="utf-8").splitlines():
            stripped = line.strip()
            if stripped.startswith("["):
                in_pkg = stripped == "[package]"
                continue
            if in_pkg:
                nm = re.match(r'^name\s*=\s*"([^"]+)"', stripped)
                if nm:
                    names.append(nm.group(1))
                    break
    return names


def list_semver_tags() -> list[tuple[SemVer, str]]:
    res = run_git(["tag", "--list", "v*"])
    tags: list[tuple[SemVer, str]] = []
    for line in res.stdout.splitlines():
        tag = line.strip()
        parsed = SemVer.parse(tag)
        if parsed is not None and tag == parsed.tag:
            tags.append((parsed, tag))
    tags.sort(key=lambda item: item[0], reverse=True)
    return tags


def tag_exists(tag: str) -> bool:
    res = run_git(["rev-parse", "-q", "--verify", f"refs/tags/{tag}"], check=False)
    return res.returncode == 0


def read_commits(rev_range: str) -> list[CommitInfo]:
    res = run_git(["log", "--format=%H%x1f%h%x1f%s%x1f%b%x1e", rev_range])
    commits: list[CommitInfo] = []
    for record in res.stdout.split("\x1e"):
        record = record.strip("\n")
        if not record:
            continue
        parts = record.split("\x1f")
        if len(parts) < 4:
            continue
        sha, short_sha, subject, body = (
            parts[0].strip(),
            parts[1].strip(),
            parts[2].strip(),
            parts[3].strip(),
        )
        if subject:
            commits.append(
                CommitInfo(sha=sha, short_sha=short_sha, subject=subject, body=body)
            )
    return commits


def classify_auto_bump(commits: list[CommitInfo], base: SemVer) -> tuple[str, str]:
    has_breaking = False
    has_feat = False
    for c in commits:
        if c.subject.startswith("chore(release):"):
            continue
        m = CONVENTIONAL_RE.match(c.subject)
        if m:
            ctype = m.group("type").lower()
            if m.group("breaking") or BREAKING_BODY_RE.search(c.body):
                has_breaking = True
            if ctype == "feat":
                has_feat = True
        elif BREAKING_BODY_RE.search(c.body):
            has_breaking = True

    if has_breaking:
        if base.major == 0:
            return "minor", "breaking change on 0.x bumps minor"
        return "major", "breaking change bumps major"
    if has_feat:
        return "minor", "feat commit(s) since last tag bump minor"
    return "patch", "non-feature commit(s) since last tag bump patch"


def apply_bump(base: SemVer, bump: str) -> SemVer:
    if bump == "major":
        return SemVer(base.major + 1, 0, 0)
    if bump == "minor":
        return SemVer(base.major, base.minor + 1, 0)
    if bump == "patch":
        return SemVer(base.major, base.minor, base.patch + 1)
    raise SystemExit(f"Unsupported bump kind: {bump}")


def compute_release_plan(bump: str, explicit_version: str | None) -> ReleasePlan:
    cargo_ver = read_workspace_version()
    tags = list_semver_tags()
    latest_ver, latest_tag = (tags[0][0], tags[0][1]) if tags else (None, None)

    rev_range = f"{latest_tag}..HEAD" if latest_tag else "HEAD"
    commits = read_commits(rev_range)
    meaningful = [c for c in commits if not c.subject.startswith("chore(release):")]

    if explicit_version:
        parsed = SemVer.parse(explicit_version)
        if parsed is None:
            raise SystemExit(f"Invalid --version '{explicit_version}' (expected X.Y.Z)")
        next_ver = parsed
        bump_applied = "explicit"
        reason = f"explicit version {next_ver}"
    elif latest_ver is None:
        if bump == "auto":
            next_ver = cargo_ver
            bump_applied = "initial"
            reason = f"initial release using Cargo.toml version {cargo_ver}"
        else:
            next_ver = apply_bump(cargo_ver, bump)
            bump_applied = bump
            reason = f"initial release with explicit --bump {bump}"
    else:
        if bump == "auto":
            if not meaningful:
                raise SystemExit(
                    f"No new commits since {latest_tag}; pass --bump patch|minor|major to force a release."
                )
            bump_applied, reason = classify_auto_bump(meaningful, latest_ver)
        else:
            bump_applied = bump
            reason = f"explicit --bump {bump} from {latest_tag}"
        next_ver = apply_bump(latest_ver, bump_applied)

    if tag_exists(next_ver.tag):
        raise SystemExit(f"Tag {next_ver.tag} already exists.")

    return ReleasePlan(
        cargo_version=cargo_ver,
        latest_tag=latest_tag,
        next_version=next_ver,
        bump_applied=bump_applied,
        reason=reason,
        commit_count=len(meaningful),
        needs_bump_commit=(next_ver != cargo_ver),
    )


def update_cargo_version(new_version: SemVer) -> None:
    cargo_toml = ROOT / "Cargo.toml"
    lines = cargo_toml.read_text(encoding="utf-8").splitlines(keepends=True)
    in_ws_pkg = False
    replaced = False
    out_lines: list[str] = []
    for line in lines:
        stripped = line.strip()
        if stripped.startswith("["):
            in_ws_pkg = stripped == "[workspace.package]"
        elif (
            in_ws_pkg and not replaced and re.match(r'^version\s*=\s*"[^"]+"', stripped)
        ):
            line = re.sub(r'^(\s*version\s*=\s*)"[^"]+"', rf'\1"{new_version}"', line)
            replaced = True
        out_lines.append(line)
    if not replaced:
        raise SystemExit("Failed to update [workspace.package] version in Cargo.toml")
    cargo_toml.write_text("".join(out_lines), encoding="utf-8")

    # Keep workspace package versions in Cargo.lock in sync so `cargo build --locked` passes.
    member_names = set(read_workspace_member_names())
    cargo_lock = ROOT / "Cargo.lock"
    if cargo_lock.is_file() and member_names:
        lock_text = cargo_lock.read_text(encoding="utf-8")
        blocks = lock_text.split("[[package]]")
        updated_blocks = [blocks[0]]
        updated_names: set[str] = set()
        for block in blocks[1:]:
            nm = re.search(r'^name\s*=\s*"([^"]+)"', block, re.MULTILINE)
            has_source = re.search(r"^source\s*=", block, re.MULTILINE) is not None
            if nm and nm.group(1) in member_names and not has_source:
                block = re.sub(
                    r'^(version\s*=\s*)"[^"]+"',
                    rf'\1"{new_version}"',
                    block,
                    count=1,
                    flags=re.MULTILINE,
                )
                updated_names.add(nm.group(1))
            updated_blocks.append(block)
        missing = member_names - updated_names
        if missing:
            raise SystemExit(
                f"Cargo.lock missing workspace package entries: {sorted(missing)}"
            )
        cargo_lock.write_text("[[package]]".join(updated_blocks), encoding="utf-8")

    if shutil.which("cargo"):
        res = subprocess.run(
            ["cargo", "metadata", "--locked", "--format-version", "1"],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            check=False,
        )
        if res.returncode != 0:
            raise SystemExit(
                f"cargo metadata --locked failed after version sync:\n{res.stderr}"
            )


def repo_https_url() -> str | None:
    res = run_git(["remote", "get-url", "origin"], check=False)
    if res.returncode != 0:
        return None
    raw = res.stdout.strip()
    if raw.startswith("git@github.com:"):
        raw = "https://github.com/" + raw[len("git@github.com:") :]
    raw = raw.removesuffix(".git")
    if raw.startswith("https://github.com/"):
        return raw
    return None


def find_previous_tag(target_tag: str | None) -> str | None:
    tags = list_semver_tags()
    if not tags:
        return None
    if target_tag is None:
        return tags[0][1]
    target_ver = SemVer.parse(target_tag)
    if target_ver is None:
        return None
    for ver, tag in tags:
        if ver < target_ver:
            return tag
    return None


def render_release_notes(tag: str, from_tag: str | None) -> str:
    end_ref = tag if tag_exists(tag) else "HEAD"
    rev_range = f"{from_tag}..{end_ref}" if from_tag else end_ref
    commits = [
        c
        for c in read_commits(rev_range)
        if not c.subject.startswith("chore(release):")
    ]

    sections: dict[str, list[CommitInfo]] = {
        "Features": [],
        "Bug Fixes": [],
        "Performance": [],
        "Other Changes": [],
    }
    for c in commits:
        m = CONVENTIONAL_RE.match(c.subject)
        ctype = m.group("type").lower() if m else ""
        if ctype == "feat":
            sections["Features"].append(c)
        elif ctype == "fix":
            sections["Bug Fixes"].append(c)
        elif ctype == "perf":
            sections["Performance"].append(c)
        else:
            sections["Other Changes"].append(c)

    lines: list[str] = [f"## What's Changed in {tag}", ""]
    any_entry = False
    for heading, items in sections.items():
        if not items:
            continue
        any_entry = True
        lines.append(f"### {heading}")
        for c in items:
            lines.append(f"- {c.subject} (`{c.short_sha}`)")
        lines.append("")

    if not any_entry:
        lines.append("- Maintenance release.")
        lines.append("")

    lines.extend(
        [
            "### Downloads",
            "- **Windows (x64)**: `Simpul-*-windows-x64.zip` (portable + `Install-Simpul.ps1`) or standalone `simpul-*.exe`",
            "- **macOS (Apple Silicon & Intel universal)**: `Simpul-*-macos-universal.dmg` or `Simpul-*-macos-universal.zip`",
            "- **Linux (x64)**: `Simpul-*-linux-x64.tar.gz` (includes `install.sh`)",
            "- **Checksums**: `SHA256SUMS.txt`",
            "",
        ]
    )

    repo_url = repo_https_url()
    if repo_url and from_tag:
        lines.append(f"**Full Changelog**: {repo_url}/compare/{from_tag}...{tag}")
        lines.append("")
    elif repo_url:
        lines.append(f"**Commits**: {repo_url}/commits/{tag}")
        lines.append("")

    return "\n".join(lines)


def ensure_clean_worktree() -> None:
    res = run_git(["status", "--porcelain"])
    if res.stdout.strip():
        raise SystemExit(
            "Working tree has uncommitted changes. Commit or stash them before cutting a release."
        )


def write_github_output(pairs: dict[str, str]) -> None:
    out_path = os.environ.get("GITHUB_OUTPUT")
    if not out_path:
        return
    with Path(out_path).open("a", encoding="utf-8") as fh:
        fh.writelines(f"{key}={value}\n" for key, value in pairs.items())


def cmd_next(args: argparse.Namespace) -> int:
    plan = compute_release_plan(args.bump, args.version)
    payload = {
        "cargo_version": str(plan.cargo_version),
        "latest_tag": plan.latest_tag,
        "next_version": str(plan.next_version),
        "tag": plan.next_version.tag,
        "bump": plan.bump_applied,
        "reason": plan.reason,
        "commits": plan.commit_count,
        "needs_bump_commit": plan.needs_bump_commit,
    }
    if args.json:
        print(json.dumps(payload, indent=2))
    else:
        print(plan.next_version.tag)
    write_github_output(
        {
            "version": str(plan.next_version),
            "tag": plan.next_version.tag,
            "bump": plan.bump_applied,
            "reason": plan.reason,
            "latest_tag": plan.latest_tag or "",
            "needs_bump_commit": "true" if plan.needs_bump_commit else "false",
        }
    )
    return 0


def cmd_notes(args: argparse.Namespace) -> int:
    tag = args.tag
    if not tag:
        plan = compute_release_plan("auto", None)
        tag = plan.next_version.tag
    from_tag = args.from_tag if args.from_tag is not None else find_previous_tag(tag)
    notes = render_release_notes(tag, from_tag)
    if args.out:
        Path(args.out).write_text(notes, encoding="utf-8")
    else:
        print(notes, end="")
    return 0


def cmd_cut(args: argparse.Namespace) -> int:
    if not args.dry_run:
        ensure_clean_worktree()

    plan = compute_release_plan(args.bump, args.version)
    tag = plan.next_version.tag
    notes = render_release_notes(tag, plan.latest_tag)

    print(f"Current Cargo.toml version : {plan.cargo_version}")
    print(f"Latest release tag         : {plan.latest_tag or '(none)'}")
    print(f"Next release version       : {plan.next_version} ({tag})")
    print(f"Bump reason                : {plan.reason} ({plan.commit_count} commit(s))")
    print(
        f"Update Cargo.toml/lock     : {'yes' if plan.needs_bump_commit else 'no (already matches)'}"
    )

    if args.dry_run:
        print("\n--- Release Notes Preview ---\n")
        print(notes, end="")
        write_github_output(
            {
                "version": str(plan.next_version),
                "tag": tag,
                "bump": plan.bump_applied,
                "reason": plan.reason,
            }
        )
        return 0

    if plan.needs_bump_commit:
        update_cargo_version(plan.next_version)
        run_git(["add", "Cargo.toml", "Cargo.lock"])
        run_git(["commit", "-m", f"chore(release): {tag}"])

    run_git(["tag", "-a", tag, "-m", f"Simpul {tag}"])

    if not args.no_push:
        if plan.needs_bump_commit:
            branch = run_git(["rev-parse", "--abbrev-ref", "HEAD"]).stdout.strip()
            push_ref = "HEAD:main" if branch == "HEAD" else f"HEAD:{branch}"
            run_git(["push", "origin", push_ref])
        run_git(["push", "origin", tag])

    write_github_output(
        {
            "version": str(plan.next_version),
            "tag": tag,
            "bump": plan.bump_applied,
            "reason": plan.reason,
        }
    )
    print(
        f"Created tag {tag}"
        + (" (not pushed)" if args.no_push else " and pushed to origin.")
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Simpul automated semver and release helper"
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_next = sub.add_parser(
        "next", help="Compute the next semver tag without modifying git"
    )
    p_next.add_argument(
        "--bump", choices=["auto", "patch", "minor", "major"], default="auto"
    )
    p_next.add_argument("--version", default=None, help="Explicit X.Y.Z override")
    p_next.add_argument("--json", action="store_true", help="Emit JSON output")
    p_next.set_defaults(func=cmd_next)

    p_notes = sub.add_parser("notes", help="Generate Markdown release notes for a tag")
    p_notes.add_argument(
        "--tag", default=None, help="Target tag (defaults to next computed tag)"
    )
    p_notes.add_argument(
        "--from-tag", default=None, help="Override previous tag for changelog range"
    )
    p_notes.add_argument("--out", default=None, help="Write Markdown notes to file")
    p_notes.set_defaults(func=cmd_notes)

    p_cut = sub.add_parser("cut", help="Bump version (if needed), tag vX.Y.Z, and push")
    p_cut.add_argument(
        "--bump", choices=["auto", "patch", "minor", "major"], default="auto"
    )
    p_cut.add_argument("--version", default=None, help="Explicit X.Y.Z override")
    p_cut.add_argument(
        "--dry-run", action="store_true", help="Preview version and notes only"
    )
    p_cut.add_argument(
        "--no-push", action="store_true", help="Commit and tag locally without pushing"
    )
    p_cut.set_defaults(func=cmd_cut)

    args = parser.parse_args()
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
