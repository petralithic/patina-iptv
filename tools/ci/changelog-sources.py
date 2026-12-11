#!/usr/bin/env python3
"""The sources of a release's notes, and the gate that every one is covered.

Pull requests never edit CHANGELOG.md. A release-prep pull request writes the
release's section from the pull requests merged since the last tag
(docs/release.md, "Release notes"):

  changelog-sources.py list  [--version V] [--since TAG] [--ref REF] [--output PATH]
  changelog-sources.py check [--version V] [--since TAG] [--ref REF] [--changelog PATH]
  changelog-sources.py guard --base SHA --head SHA --branch NAME --same-repository true|false

`list` writes JSON: each merged pull request's number, title, labels, body and
Release note (from `gh pr view`), the CHANGELOG.md lines its merge added, and
any entries still under `## [Unreleased]`. `check` needs only git: every pull
request merged since the tag must be cited by an entry of `## [V]` or carry a
skip record there, and every citation and skip must name one of them. `guard`
runs on pull requests: only a release-prep branch may change CHANGELOG.md.

Conventions, all inside the `## [V]` section:

- An entry is a top-level `- ` bullet. It ends with an HTML comment naming the
  pull requests it describes, `<!-- #812 -->` or `<!-- #812 #815 -->`, so the
  rendered changelog and the update summary show no numbers.
- A pull request with no user-facing change goes into a skip record, one per
  line with its reason:
      <!-- skipped:
      #803 tests only
      #812 CI: Windows lane split
      -->
- `## [Unreleased]` is gone or empty: its entries belong to a version.

The pull requests of a release are the first-parent commits of REF since the
tag: merge commits ("Merge pull request #N from owner/branch") and squash
merges (a subject ending in "(#N)"). A release-prep pull request (a branch
named `release/...`, or a squash merge titled "Prepare <version>") is not one
of them. VERSION defaults to the workspace version; the tag defaults to the
newest `v*` tag reachable from REF other than `v<VERSION>`, and for a stable
version the newest stable tag, so a stable section covers its betas too.
"""
import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]
CHANGELOG = "CHANGELOG.md"
RELEASE_BRANCH = "release/"
MERGE = re.compile(r"Merge pull request #([0-9]+) from (\S+)")
SQUASH = re.compile(r".*\(#([0-9]+)\)")
PREPARE = re.compile(r"Prepare v?[0-9]+\.[0-9]+\.[0-9]+(?:-beta\.[0-9]+)? \(#[0-9]+\)")
COMMENT = re.compile(r"<!--(.*?)-->", re.S)
CITATION = re.compile(r"\s*#[0-9]+(?:[\s,]+#[0-9]+)*\s*")
SKIP_LINE = re.compile(r"#([0-9]+)\s+(\S.*)")
ENTRY_CITATION = re.compile(r"<!--(" + CITATION.pattern + r")-->\s*$")


def git(*arguments, cwd=ROOT):
    return subprocess.run(["git", *arguments], cwd=cwd, check=True, capture_output=True, text=True).stdout


def workspace_version(root=ROOT):
    return tomllib.loads((Path(root) / "Cargo.toml").read_text())["workspace"]["package"]["version"]


def default_since(version, ref="HEAD", cwd=ROOT):
    """The newest `v*` tag reachable from `ref` that is not `v<version>`;
    for a stable version, the newest stable tag."""
    arguments = ["describe", "--tags", "--abbrev=0", "--match", "v*", "--exclude", f"v{version}"]
    if "-beta." not in version:
        arguments += ["--exclude", "v*-beta.*"]
    try:
        return git(*arguments, ref, cwd=cwd).strip()
    except subprocess.CalledProcessError as error:
        raise ValueError(f"no earlier release tag is reachable from {ref}; pass --since") from error


def is_preparation(subject, branch):
    if branch is not None:
        return branch.split("/", 1)[-1].startswith(RELEASE_BRANCH)
    return PREPARE.fullmatch(subject) is not None


def merged(since, ref="HEAD", cwd=ROOT):
    """(pull requests, release preparations, direct commits) on the first-parent
    history of `ref` since `since`, oldest first."""
    log = git("log", "--first-parent", "--reverse", "--format=%H%x00%P%x00%s", f"{since}..{ref}", cwd=cwd)
    pulls, preparations, direct, seen = [], [], [], set()
    for line in log.splitlines():
        commit, parents, subject = line.split("\0", 2)
        merge = MERGE.match(subject) if len(parents.split()) > 1 else None
        squash = None if merge else SQUASH.fullmatch(subject)
        if merge is None and squash is None:
            direct.append({"commit": commit, "subject": subject})
            continue
        number = int((merge or squash)[1])
        branch = merge[2] if merge else None
        entry = {"number": number, "commit": commit, "subject": subject}
        if is_preparation(subject, branch):
            preparations.append(entry)
        elif number not in seen:
            seen.add(number)
            pulls.append(entry)
    return pulls, preparations, direct


def added_changelog_lines(commit, cwd=ROOT):
    """The nonblank CHANGELOG.md lines a first-parent commit added."""
    diff = git("diff", "--no-color", "--unified=0", f"{commit}^1", commit, "--", CHANGELOG, cwd=cwd)
    return [line[1:] for line in diff.splitlines()
            if line.startswith("+") and not line.startswith("+++") and line[1:].strip()]


def release_note(body):
    """The PR body's Release note: None when absent or empty, "none" when the
    author said so, otherwise its text."""
    match = re.search(r"(?ims)^#{2,4}[ \t]*release notes?[ \t]*$\n(.*?)(?=^#{1,4}[ \t]|\Z)", body or "")
    if match is None:
        return None
    text = COMMENT.sub("", match[1]).strip()
    if not text:
        return None
    return "none" if re.fullmatch(r"(?i)(none|n/a)\.?", text) else text


def gh_view(number):
    fields = "number,title,labels,body,headRefName,url"
    output = subprocess.run(["gh", "pr", "view", str(number), "--json", fields],
                            check=True, capture_output=True, text=True).stdout
    return json.loads(output)


def section(text, heading):
    """The body of `## [heading]`, or None when there is no such section."""
    match = re.search(r"(?ms)^## \[" + re.escape(heading) + r"\][^\n]*\n(.*?)(?=^## |\Z)", text)
    return None if match is None else match[1]


def sources(version, since, ref="HEAD", cwd=ROOT, view=gh_view, changelog_text=None):
    """What the release-notes agent reads, as a JSON-ready dict."""
    pulls, preparations, direct = merged(since, ref, cwd)
    records = []
    for pull in pulls:
        details = view(pull["number"])
        records.append({
            "number": pull["number"],
            "title": details.get("title", pull["subject"]),
            "labels": sorted(label["name"] for label in details.get("labels", [])),
            "url": details.get("url"),
            "branch": details.get("headRefName"),
            "release_note": release_note(details.get("body")),
            "changelog_lines": added_changelog_lines(pull["commit"], cwd),
            "commit": pull["commit"],
            "body": details.get("body") or "",
        })
    if changelog_text is None:
        changelog_text = git("show", f"{ref}:{CHANGELOG}", cwd=cwd)
    unreleased = section(changelog_text, "Unreleased")
    return {
        "version": version, "since": since, "ref": ref,
        "unreleased": (unreleased or "").strip(),
        "pull_requests": records,
        "release_preparations": [pull["number"] for pull in preparations],
        "direct_commits": direct,
    }


def entries(body):
    """The top-level bullets of a section body, each with its continuation lines."""
    found, current = [], None
    for line in body.splitlines():
        if line.startswith("- "):
            current = [line]
            found.append(current)
        elif current is not None and line.strip() and line[:1].isspace():
            current.append(line)
        else:
            current = None
    return ["\n".join(lines) for lines in found]


def numbers(text):
    return [int(number) for number in re.findall(r"#([0-9]+)", text)]


def coverage_errors(changelog_text, version, pulls):
    """Every way `## [version]` fails to cover `pulls` ({number: title}) exactly."""
    errors = []
    unreleased = section(changelog_text, "Unreleased")
    if unreleased is not None and any(line.strip() and not line.startswith("#")
                                       for line in COMMENT.sub("", unreleased).splitlines()):
        errors.append(f"## [Unreleased] still has entries: move them into ## [{version}]")
    body = section(changelog_text, version)
    if body is None:
        return errors + [f"{CHANGELOG} has no ## [{version}] section"]
    skipped, cited = {}, set()
    for comment in COMMENT.findall(body):
        content = comment.strip()
        if not content.startswith("skipped:"):
            continue
        for line in content[len("skipped:"):].splitlines():
            if not line.strip():
                continue
            match = SKIP_LINE.fullmatch(line.strip())
            if match is None:
                errors.append(f"skip record line {line.strip()!r} is not '#N reason'")
                continue
            number = int(match[1])
            if number in skipped:
                errors.append(f"#{number} is skipped twice")
            skipped[number] = match[2]
    for comment in COMMENT.findall(body):
        if CITATION.fullmatch(comment):
            cited.update(numbers(comment))
    bullets = entries(COMMENT.sub(lambda match: "" if match[1].strip().startswith("skipped:") else match[0], body))
    if not bullets:
        errors.append(f"## [{version}] has no entries")
    for bullet in bullets:
        if ENTRY_CITATION.search(bullet) is None:
            first = COMMENT.sub("", bullet).splitlines()[0][2:].strip()
            errors.append(f"entry {first[:70]!r} does not end with a citation such as <!-- #123 -->")
    for number in sorted(cited & skipped.keys()):
        errors.append(f"#{number} is both cited and skipped")
    for number in sorted((cited | skipped.keys()) - pulls.keys()):
        errors.append(f"#{number} is cited or skipped but was not merged in this release")
    for number in sorted(pulls.keys() - cited - skipped.keys()):
        errors.append(f"#{number} ({pulls[number]}) has no entry and no skip record")
    return errors


def check(version, since, ref="HEAD", cwd=ROOT, changelog_text=None):
    pulls, _, _ = merged(since, ref, cwd)
    if changelog_text is None:
        changelog_text = (Path(cwd) / CHANGELOG).read_text()
    errors = coverage_errors(changelog_text, version, {pull["number"]: pull["subject"] for pull in pulls})
    if not errors:
        print(f"## [{version}] covers all {len(pulls)} pull requests merged since {since}")
    return errors


def guard(base, head, branch, same_repository, cwd=ROOT):
    """Errors for a pull request: CHANGELOG.md changes only on a release-prep
    branch of this repository, and that branch covers its release."""
    changed = git("diff", "--name-only", "--no-renames", f"{base}...{head}", cwd=cwd).split()
    if CHANGELOG not in changed:
        print(f"{CHANGELOG} unchanged")
        return []
    if not (branch.startswith(RELEASE_BRANCH) and same_repository):
        return [f"only a release-prep pull request (a {RELEASE_BRANCH}* branch of this repository) changes "
                f"{CHANGELOG}. Put the user-facing sentence in the PR's Release note instead "
                "(docs/release.md, Release notes)."]
    version = workspace_version(cwd)
    return check(version, default_since(version, "HEAD", cwd), "HEAD", cwd)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("list", "check"):
        command = commands.add_parser(name)
        command.add_argument("--version", help="release version (default: the workspace version)")
        command.add_argument("--since", help="previous release tag (default: see above)")
        command.add_argument("--ref", default="HEAD", help="last commit of the release (default: HEAD)")
        if name == "list":
            command.add_argument("--output", help="write the JSON here instead of to standard output")
        else:
            command.add_argument("--changelog", help=f"the changelog to check (default: {CHANGELOG})")
    command = commands.add_parser("guard")
    command.add_argument("--base", required=True)
    command.add_argument("--head", required=True)
    command.add_argument("--branch", required=True)
    command.add_argument("--same-repository", required=True, choices=("true", "false"))
    arguments = parser.parse_args(argv)
    try:
        if arguments.command == "guard":
            errors = guard(arguments.base, arguments.head, arguments.branch, arguments.same_repository == "true", ROOT)
        else:
            version = arguments.version or workspace_version(ROOT)
            since = arguments.since or default_since(version, arguments.ref, ROOT)
            if arguments.command == "list":
                text = json.dumps(sources(version, since, arguments.ref, ROOT), indent=2, ensure_ascii=False) + "\n"
                if arguments.output:
                    Path(arguments.output).parent.mkdir(parents=True, exist_ok=True)
                    Path(arguments.output).write_text(text)
                else:
                    sys.stdout.write(text)
                return 0
            changelog_text = Path(arguments.changelog).read_text() if arguments.changelog else None
            errors = check(version, since, arguments.ref, ROOT, changelog_text)
    except (ValueError, subprocess.CalledProcessError) as error:
        detail = getattr(error, "stderr", "") or ""
        print(f"error: {error}\n{detail}".rstrip(), file=sys.stderr)
        return 1
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
