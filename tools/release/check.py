"""The conditions for publishing a version. Used by .github/workflows/release.yml: see docs/distribution.md.

    check.py version    the commit is on main and has a version that can be published: prints version=...
    check.py tested     every test was done in this run, on this commit, and passed
"""

import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# The names that GitHub gives to the jobs of the tests, and how many there must be of each.
REQUIRED = {
    r"code / check": 1,
    r"installer / installer": 1,
    r"installer / update": 1,
    r"changes / changes \(.+\)": 2,
    r"windows / windows \(.+\)": 3,
}
# The parts of the tests on Windows 11: see tools/vm/windows/hand.py.
PARTS = "services", "unlocking", "consoles", "tasks", "restart", "startup", "reading", "commands", "standard"


def numbers(version: str) -> tuple[int, ...]:
    if not re.fullmatch(r"(0|[1-9]\d{0,3})(\.(0|[1-9]\d{0,3})){2}", version):
        raise SystemExit(f"Not a version: {version!r}")
    return tuple(int(number) for number in version.split("."))


def can_publish(version: str, published: list[str], branch: str, key: str, has_notes: bool) -> str | None:
    """Why it cannot be published."""
    if branch != "refs/heads/main":
        return f"only main can be published, not {branch}"
    if not re.fullmatch(r"[0-9a-f]{128}", key.strip()):
        return "crates/rsvc-platform/update-key.txt has no key: see tools/release/prepare.ps1"
    if newer := [tag for tag in published if numbers(tag.removeprefix("v")) >= numbers(version)]:
        return f"{version} does not come after {', '.join(newer)}: change the version in Cargo.toml"
    if not has_notes:
        return f"docs/releases/{version}.md is missing: it says what is new"
    return None


def what_is_missing(jobs: list[dict]) -> list[str]:
    """What stops the publication, from the jobs of this run."""
    problems = []
    for pattern, count in REQUIRED.items():
        found = [job for job in jobs if re.fullmatch(pattern, job["name"])]
        if len(found) != count:
            problems.append(f"{pattern}: {len(found)} and not {count}")
        problems += [f"{job['name']}: {job['conclusion']}" for job in found if job["conclusion"] != "success"]
    names = " ".join(job["name"] for job in jobs if job["name"].startswith("windows / windows"))
    problems += [f"Windows 11 without the part {part}" for part in PARTS if not re.search(rf"\b{part}\b", names)]
    return problems


def ask_github(address: str) -> list:
    command = ["gh", "api", "--paginate", "--slurp", f"repos/{os.environ['GITHUB_REPOSITORY']}/{address}"]
    return json.loads(subprocess.run(command, check=True, capture_output=True, text=True).stdout)


def main() -> None:
    match sys.argv[1:]:
        case ["version"]:
            version = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]["version"]
            tags = [tag["ref"].removeprefix("refs/tags/") for page in ask_github("git/matching-refs/tags/v") for tag in page]
            key = (ROOT / "crates/rsvc-platform/update-key.txt").read_text("utf-8")
            has_notes = (ROOT / f"docs/releases/{version}.md").is_file()
            if problem := can_publish(version, tags, os.environ["GITHUB_REF"], key, has_notes):
                raise SystemExit(problem)
            print(f"version={version}")
        case ["tested"]:
            pages = ask_github(f"actions/runs/{os.environ['GITHUB_RUN_ID']}/jobs?per_page=100")
            if problems := what_is_missing([job for page in pages for job in page["jobs"]]):
                raise SystemExit("Not published:\n" + "\n".join(problems))
            print("Every test passed.")
        case _:
            raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
