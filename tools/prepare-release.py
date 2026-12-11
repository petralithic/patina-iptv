#!/usr/bin/env python3
"""Start a release-prep pull request: bump the version, then list the pull
requests the release's notes must cover (Python 3.11+, git and the gh CLI).

  tools/prepare-release.py [patch|minor|major|beta|MAJOR.MINOR.PATCH[-beta.N]]

With a version it runs tools/bump-version.py. Without one it keeps the
workspace version, which must not be tagged yet (a bump merged earlier).
It then writes `tools/ci/changelog-sources.py list` to
target/release-notes/<version>.json and prints that path. It writes no prose,
commits nothing and tags nothing: the agent writes the section, runs the check
and opens the "Prepare <version>" pull request (docs/release.md, Release notes).
"""
import argparse
import importlib.util
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def module(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


def tagged(version, root):
    return subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"refs/tags/v{version}"],
                          cwd=root, capture_output=True).returncode == 0


def prepare(root, requested=None, view=None):
    """(version, previous tag, pull request count, sources path) after
    bumping to `requested`, if given."""
    sources = module(root / "tools/ci/changelog-sources.py", "changelog_sources")
    if requested:
        _, version = module(root / "tools/bump-version.py", "bump_version").bump(root, requested)
    else:
        version = sources.workspace_version(root)
        if tagged(version, root):
            raise ValueError(f"v{version} is already tagged: pass patch, minor, major, beta or a version")
    since = sources.default_since(version, "HEAD", root)
    record = sources.sources(version, since, "HEAD", root, view or sources.gh_view,
                             changelog_text=(root / sources.CHANGELOG).read_text())
    path = root / "target/release-notes" / f"{version}.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(record, indent=2, ensure_ascii=False) + "\n")
    return version, since, len(record["pull_requests"]), path


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("version", nargs="?", help="patch, minor, major, beta, or an explicit version")
    arguments = parser.parse_args()
    try:
        version, since, count, path = prepare(ROOT, arguments.version)
    except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as error:
        detail = getattr(error, "stderr", "") or ""
        parser.exit(1, f"error: {error}\n{detail}")
    print(path)
    print(f"{count} pull requests merged since {since}. Write ## [{version}] in CHANGELOG.md from them, then run",
          file=sys.stderr)
    print(f"  python3 tools/ci/changelog-sources.py check --version {version}", file=sys.stderr)
    print(f"and open the draft pull request \"Prepare {version}\" from a release/v{version} branch.", file=sys.stderr)


if __name__ == "__main__":
    main()
