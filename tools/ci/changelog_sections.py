"""CHANGELOG.md sections, read the same way by every release tool.

HTML comments carry the release-notes citations and skip records
(docs/release.md, "Release notes"). They are invisible to readers, so a
heading or bullet inside one is not real: sections are found on the text with
every comment blanked out, then sliced from the original so the comments stay
available for the coverage check. An unclosed `<!--` runs to the end, as in
HTML. Standard library only.
"""
import re

COMMENT = re.compile(r"<!--.*?(?:-->|\Z)", re.S)
HEADING = re.compile(r"(?m)^## (.*)$")
NAME = re.compile(r"\[([^\]]+)\]")
BULLET = re.compile(r"[-*] ")


def blank_comments(text):
    """`text` with every comment's characters but its newlines turned into spaces."""
    return COMMENT.sub(lambda match: re.sub(r"[^\n]", " ", match[0]), text)


def strip_comments(text):
    return COMMENT.sub("", text)


def sections(text):
    """[(name, body)] for each real `## ` heading, in order. `name` is the
    bracketed name (`0.2.3` for `## [0.2.3] - 2026-12-09`), or None."""
    text = text.replace("\r\n", "\n")
    headings = list(HEADING.finditer(blank_comments(text)))
    found = []
    for index, heading in enumerate(headings):
        end = headings[index + 1].start() if index + 1 < len(headings) else len(text)
        name = NAME.match(heading[1])
        found.append((name[1] if name else None, text[heading.end():end].removeprefix("\n")))
    return found


def section(text, name):
    """The body of the one `## [name]` section, or None. Two such sections
    are an error: no tool may silently pick one."""
    found = [body for heading, body in sections(text) if heading == name]
    if len(found) > 1:
        raise ValueError(f"CHANGELOG.md has {len(found)} ## [{name}] sections")
    return found[0] if found else None


def entries(body):
    """The top-level `- ` or `* ` bullets of a section body, each with its
    indented continuation lines. Bullets inside comments do not count."""
    found, current = [], None
    original, masked = body.split("\n"), blank_comments(body).split("\n")
    for line, visible in zip(original, masked):
        if BULLET.match(visible):
            current = [line]
            found.append(current)
        elif current is not None and visible.strip() and visible[:1].isspace():
            current.append(line)
        else:
            current = None
    return ["\n".join(lines) for lines in found]


def has_entries(body):
    """Whether a section body has a bullet with visible text."""
    return any(strip_comments(entry)[2:].strip() for entry in entries(body or ""))
