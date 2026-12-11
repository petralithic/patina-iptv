#!/usr/bin/env python3
"""Start a release-prep pull request: list the pull requests the release's
notes must cover, then bump the version (Python 3.11+, git and the gh CLI).

  tools/prepare-release.py [patch|minor|major|beta|MAJOR.MINOR.PATCH[-beta.N]] [--since TAG]

With a version it bumps as tools/bump-version.py does. Without one it keeps
the workspace version, which must not be tagged yet (a bump merged earlier,
or a rerun after this script already bumped). The version is computed first
and the pull requests gathered next, so a failure (no tag, gh unavailable)
leaves the tree untouched; the bump is written last.

It writes `tools/ci/changelog-sources.py list` to
target/release-notes/<version>.full.json and its compact form to
target/release-notes/<version>.json, and prints the compact path. `--since`
covers every pull request since an older tag, for a release prepared after a
tag that never shipped; the section then needs a `<!-- since: TAG -->` record.
It writes no prose, commits nothing and tags nothing (docs/release.md,
Release notes).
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


def prepare(root, requested=None, since=None, view=None):
    """(version, previous tag, pull request count, compact sources path)."""
    sources = module(root / "tools/ci/changelog-sources.py", "changelog_sources")
    bump = module(root / "tools/bump-version.py", "bump_version").bump
    if requested:
        _, version = bump(root, requested, dry_run=True)
    else:
        version = sources.workspace_version(root)
        if sources.tag_exists(f"v{version}", root):
            raise ValueError(f"v{version} is already tagged: pass patch, minor, major, beta or a version")
    default = sources.default_since(version, "HEAD", root)
    # Without --since, a rerun keeps the range the section's since record names.
    since = sources.release_range(version, "HEAD", root, (root / sources.CHANGELOG).read_text(), since)
    record = sources.sources(version, since, "HEAD", root, view,
                             changelog_text=(root / sources.CHANGELOG).read_text())
    directory = root / "target/release-notes"
    directory.mkdir(parents=True, exist_ok=True)
    (directory / f"{version}.full.json").write_text(json.dumps(record, indent=2, ensure_ascii=False) + "\n")
    path = directory / f"{version}.json"
    path.write_text(json.dumps(sources.compact(record), indent=2, ensure_ascii=False) + "\n")
    if requested:
        _, written = bump(root, requested)
        if written != version:
            raise ValueError(f"the bump wrote {written}, not the {version} it previewed")
    return version, since, default, len(record["pull_requests"]), path


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("version", nargs="?", help="patch, minor, major, beta, or an explicit version")
    parser.add_argument("--since", help="cover every pull request since this older tag")
    arguments = parser.parse_args(argv)
    try:
        version, since, default, count, path = prepare(ROOT, arguments.version, arguments.since)
    except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as error:
        detail = getattr(error, "stderr", "") or ""
        parser.exit(1, f"error: {error}\n{detail}")
    print(path)
    print(f"{count} pull requests merged since {since}. Write ## [{version}] in CHANGELOG.md from them.",
          file=sys.stderr)
    if since != default:
        print(f"The section reaches past {default}: add <!-- since: {since} --> to it.", file=sys.stderr)
    print(f"Then run python3 tools/ci/changelog-sources.py check --version {version} and open the draft "
          f"pull request \"Prepare {version}\" from the release/v{version} branch.", file=sys.stderr)


if __name__ == "__main__":
    main()
