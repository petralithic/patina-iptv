#!/usr/bin/env python3
"""The release-notes sources, their coverage gate and the CHANGELOG.md guard,
against throwaway git repositories and a fake `gh`. No network."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent


def module(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


sources = module(HERE / "changelog-sources.py", "changelog_sources")

GIT_ENVIRONMENT = {
    "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
    "GIT_AUTHOR_NAME": "Synthetic", "GIT_AUTHOR_EMAIL": "synthetic@example.invalid",
    "GIT_COMMITTER_NAME": "Synthetic", "GIT_COMMITTER_EMAIL": "synthetic@example.invalid",
}

BASE_CHANGELOG = "# Changelog\n\n## [Unreleased]\n\n## [1.0.0] - 2026-01-01\n\n- First release.\n"


class Repository:
    """A synthetic master branch with merged and squashed pull requests."""

    def __init__(self, root):
        self.root = Path(root)
        self.run("init", "--quiet", "--initial-branch=master")
        self.write({"Cargo.toml": '[workspace.package]\nversion = "1.1.0-beta.1"\n', "CHANGELOG.md": BASE_CHANGELOG})
        self.commit("Initial synthetic release")
        self.run("tag", "v1.0.0")

    def run(self, *arguments):
        environment = {**os.environ, **GIT_ENVIRONMENT}
        return subprocess.run(["git", *arguments], cwd=self.root, check=True, capture_output=True, text=True,
                              env=environment).stdout.strip()

    def write(self, files):
        for name, text in files.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.run("add", "--all")

    def commit(self, subject, files=None):
        if files:
            self.write(files)
        self.run("commit", "--quiet", "--allow-empty", "-m", subject)
        return self.run("rev-parse", "HEAD")

    def merge(self, number, branch, files=None):
        """A GitHub-style merge commit of a branch with one commit."""
        local = "pr-" + branch.replace("/", "-")
        self.run("switch", "--quiet", "-c", local)
        self.commit(f"Synthetic change {number}", files or {f"src/{local}.txt": "synthetic\n"})
        self.run("switch", "--quiet", "master")
        self.run("merge", "--quiet", "--no-ff", local, "-m",
                 f"Merge pull request #{number} from synthetic-owner/{branch}")
        return self.run("rev-parse", "HEAD")

    def squash(self, number, title, files=None):
        return self.commit(f"{title} (#{number})", files or {f"src/{number}.txt": "synthetic\n"})


def fake_view(bodies):
    def view(number):
        return {"number": number, "title": f"Synthetic PR {number}", "labels": [{"name": "zeta"}, {"name": "alpha"}],
                "body": bodies.get(number, ""), "headRefName": f"feature/{number}",
                "url": f"https://example.invalid/pull/{number}"}
    return view


def changelog(section, unreleased=""):
    return ("# Changelog\n\n" + (f"## [Unreleased]\n\n{unreleased}\n" if unreleased is not None else "")
            + f"## [1.1.0-beta.1] - 2026-02-01\n\n{section}\n## [1.0.0] - 2026-01-01\n\n- First release.\n")


class Fixture(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.repo = Repository(self.temporary.name)
        self.repo.merge(11, "feature/guide", {
            "CHANGELOG.md": BASE_CHANGELOG.replace("## [Unreleased]\n", "## [Unreleased]\n\n- Guide opens faster.\n")})
        self.repo.squash(12, "Fix synthetic playback, keeping (#3) in the title")
        self.repo.commit("Direct synthetic commit")
        self.repo.merge(13, "ci/lanes")
        self.repo.merge(14, "release/v1.0.1")
        self.repo.squash(15, "Prepare 1.0.1")
        self.repo.merge(11, "feature/guide-again")


class Listing(Fixture):
    def test_merges_and_squashes_are_listed_once_without_release_preparations(self):
        pulls, preparations, direct = sources.merged("v1.0.0", "HEAD", self.repo.root)
        self.assertEqual([pull["number"] for pull in pulls], [11, 12, 13])
        self.assertEqual([pull["number"] for pull in preparations], [14, 15])
        self.assertEqual([commit["subject"] for commit in direct], ["Direct synthetic commit"])

    def test_the_previous_tag_skips_the_own_tag_and_for_stable_every_beta(self):
        self.repo.run("tag", "v1.1.0-beta.1")
        self.repo.commit("After the beta")
        self.repo.run("tag", "v1.1.0-beta.2")
        root = self.repo.root
        self.assertEqual(sources.default_since("1.1.0-beta.2", "HEAD", root), "v1.1.0-beta.1")
        self.assertEqual(sources.default_since("1.1.0-beta.3", "HEAD", root), "v1.1.0-beta.2")
        self.assertEqual(sources.default_since("1.1.0", "HEAD", root), "v1.0.0")
        with self.assertRaisesRegex(ValueError, "--since"):
            sources.default_since("1.0.0", "v1.0.0", root)

    def test_the_agent_reads_titles_bodies_release_notes_and_old_changelog_lines(self):
        bodies = {11: "## Description\n\nSynthetic.\n\n## Release note\n\nThe guide opens faster.\n\n## Pre-merge\n",
                  12: "## Release note\n\n<!-- One sentence, or none. -->\n",
                  13: "### Release note\n\nNone.\n"}
        text = changelog("- Entry. <!-- #11 -->\n", unreleased="- Guide opens faster.\n")
        record = sources.sources("1.1.0-beta.1", "v1.0.0", "HEAD", self.repo.root, fake_view(bodies), text)
        self.assertEqual(record["since"], "v1.0.0")
        self.assertEqual(record["unreleased"], "- Guide opens faster.")
        self.assertEqual(record["release_preparations"], [14, 15])
        first, second, third = record["pull_requests"]
        self.assertEqual(first["release_note"], "The guide opens faster.")
        self.assertEqual(first["changelog_lines"], ["- Guide opens faster."])
        self.assertEqual(first["labels"], ["alpha", "zeta"])
        self.assertIsNone(second["release_note"])
        self.assertEqual(second["changelog_lines"], [])
        self.assertEqual(third["release_note"], "none")
        self.assertIsNone(sources.release_note("No section at all."))
        # The default reads CHANGELOG.md at the ref, not the working tree.
        record = sources.sources("1.1.0-beta.1", "v1.0.0", "HEAD", self.repo.root, fake_view({}))
        self.assertEqual(record["unreleased"], "- Guide opens faster.")


SKIPS = "<!-- skipped:\n#13 CI only\n-->\n"
COVERED = ("### Fixed\n\n- The guide opens faster. <!-- #11 -->\n"
           "- Playback recovers\n  after a dropped stream. <!-- #12, #11 -->\n\n" + SKIPS)


class Coverage(unittest.TestCase):
    pulls = {11: "Guide", 12: "Playback", 13: "CI"}

    def errors(self, section, unreleased=""):
        return sources.coverage_errors(changelog(section, unreleased), "1.1.0-beta.1", self.pulls)

    def test_every_pull_request_cited_or_skipped_passes(self):
        self.assertEqual(self.errors(COVERED), [])
        self.assertEqual(self.errors(COVERED, unreleased=None), [])
        self.assertEqual(self.errors(COVERED, unreleased="### Added\n\n<!-- nothing yet -->\n"), [])

    def test_an_uncovered_pull_request_fails(self):
        errors = self.errors(COVERED.replace(SKIPS, ""))
        self.assertEqual(errors, ["#13 (CI) has no entry and no skip record"])

    def test_a_citation_or_skip_outside_the_release_fails(self):
        self.assertIn("#99 is cited or skipped but was not merged in this release",
                      self.errors(COVERED.replace("<!-- #11 -->", "<!-- #11 #99 -->")))
        self.assertIn("#98 is cited or skipped but was not merged in this release",
                      self.errors(COVERED.replace("#13 CI only", "#13 CI only\n#98 elsewhere")))

    def test_ambiguous_or_malformed_records_fail(self):
        self.assertIn("#11 is both cited and skipped", self.errors(COVERED.replace("#13 CI only", "#13 CI\n#11 x")))
        self.assertIn("#13 is skipped twice", self.errors(COVERED.replace("#13 CI only", "#13 CI\n#13 again")))
        self.assertTrue(any("is not '#N reason'" in error for error in self.errors(COVERED.replace("#13 CI only", "#13"))))

    def test_every_entry_ends_with_a_citation(self):
        errors = self.errors(COVERED + "\n- An uncited entry about #12.\n")
        self.assertEqual(len(errors), 1)
        self.assertIn("An uncited entry", errors[0])
        # A citation in the middle of a bullet is not at its end.
        errors = self.errors(COVERED.replace("- The guide opens faster. <!-- #11 -->",
                                             "- The guide <!-- #11 --> opens faster."))
        self.assertTrue(any("does not end with a citation" in error for error in errors))

    def test_a_missing_or_empty_section_or_leftover_unreleased_entries_fail(self):
        self.assertIn("## [1.1.0-beta.1] has no entries", self.errors("### Fixed\n\n" + SKIPS))
        self.assertIn("## [Unreleased] still has entries: move them into ## [1.1.0-beta.1]",
                      self.errors(COVERED, unreleased="- Leftover.\n"))
        text = "# Changelog\n\n## [Unreleased]\n\n- Guide.\n\n## [1.0.0]\n\n- First.\n"
        self.assertIn("CHANGELOG.md has no ## [1.1.0-beta.1] section",
                      sources.coverage_errors(text, "1.1.0-beta.1", self.pulls))
        # The section is exact: a longer version's heading is another release.
        self.assertIn("CHANGELOG.md has no ## [1.1.0-beta.1] section",
                      sources.coverage_errors(changelog(COVERED).replace("[1.1.0-beta.1]", "[1.1.0-beta.10]"),
                                              "1.1.0-beta.1", self.pulls))


class CheckAndGuard(Fixture):
    def setUp(self):
        super().setUp()
        self.base = self.repo.run("rev-parse", "HEAD")

    def check(self, *arguments):
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr), contextlib.redirect_stdout(io.StringIO()):
            code = sources.main(list(arguments))
        return code, stderr.getvalue()

    def test_check_reads_git_and_the_changelog_only(self):
        path = self.repo.root / "prepared.md"
        path.write_text(changelog(COVERED, unreleased=None))
        arguments = ["check", "--version", "1.1.0-beta.1", "--since", "v1.0.0", "--changelog", str(path)]
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(sources.check("1.1.0-beta.1", "v1.0.0", "HEAD", self.repo.root, path.read_text()), [])
        old_root, sources.ROOT = sources.ROOT, self.repo.root
        try:
            self.assertEqual(self.check(*arguments), (0, ""))
            path.write_text(changelog(COVERED.replace(SKIPS, ""), unreleased=None))
            code, stderr = self.check(*arguments)
            self.assertEqual(code, 1)
            self.assertIn("#13", stderr)
            code, stderr = self.check("check", "--version", "1.0.0")
            self.assertEqual(code, 1)
            self.assertIn("--since", stderr)
        finally:
            sources.ROOT = old_root

    def pull_request(self, branch, files):
        self.repo.run("switch", "--quiet", "-c", branch.replace("/", "-"))
        head = self.repo.commit("Synthetic pull request", files)
        self.repo.run("switch", "--quiet", "--detach", head)
        return head

    def guard(self, head, branch, same=True):
        with contextlib.redirect_stdout(io.StringIO()):
            return sources.guard(self.base, head, branch, same, self.repo.root)

    def test_an_ordinary_pull_request_may_not_touch_the_changelog(self):
        untouched = self.pull_request("feature/quiet", {"src/quiet.txt": "synthetic\n"})
        self.assertEqual(self.guard(untouched, "feature/quiet"), [])
        touched = self.pull_request("feature/noisy", {"CHANGELOG.md": BASE_CHANGELOG + "\n- Noise.\n"})
        errors = self.guard(touched, "feature/noisy")
        self.assertEqual(len(errors), 1)
        self.assertIn("Release note", errors[0])
        # A fork's branch named release/* is still not a release-prep PR.
        self.assertEqual(len(self.guard(touched, "release/v1.1.0-beta.1", same=False)), 1)

    def test_a_release_prep_branch_must_cover_its_release(self):
        prepared = self.pull_request("release/v1.1.0-beta.1", {"CHANGELOG.md": changelog(COVERED, unreleased=None)})
        self.assertEqual(self.guard(prepared, "release/v1.1.0-beta.1"), [])
        self.repo.run("switch", "--quiet", "master")
        partial = self.pull_request("release/v1.1.0-beta.1-partial",
                                    {"CHANGELOG.md": changelog(COVERED.replace(SKIPS, ""), unreleased=None)})
        self.assertEqual(self.guard(partial, "release/v1.1.0-beta.1"), ["#13 (Merge pull request #13 from "
                                                                         "synthetic-owner/ci/lanes) has no entry and no skip record"])


class Prepare(Fixture):
    def setUp(self):
        super().setUp()
        tools = self.repo.root / "tools"
        (tools / "ci").mkdir(parents=True)
        for name in ("prepare-release.py", "bump-version.py", "ci/changelog-sources.py"):
            shutil.copy(HERE.parent / name, tools / name)
        self.prepare = module(tools / "prepare-release.py", "prepare_release")

    def test_an_untagged_version_is_kept_and_its_sources_listed(self):
        version, since, count, path = self.prepare.prepare(self.repo.root, view=fake_view({}))
        self.assertEqual((version, since, count), ("1.1.0-beta.1", "v1.0.0", 3))
        self.assertEqual(path, self.repo.root / "target/release-notes/1.1.0-beta.1.json")
        self.assertEqual([pull["number"] for pull in json.loads(path.read_text())["pull_requests"]], [11, 12, 13])

    def test_a_tagged_version_needs_a_bump(self):
        self.repo.run("tag", "v1.1.0-beta.1")
        with self.assertRaisesRegex(ValueError, "already tagged"):
            self.prepare.prepare(self.repo.root, view=fake_view({}))


if __name__ == "__main__":
    unittest.main()
