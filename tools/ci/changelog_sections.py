"""CHANGELOG.md sections, read the same way by every release tool.

HTML comments carry the release-notes citations and skip records
(docs/release.md, "Release notes"). Readers never see them, so a heading or
bullet inside one is not real, and neither is one inside a fenced code block.
The whole file is scanned once: comments (an unclosed `<!--` runs to the end,
as in HTML) and fenced code blocks are located, and headings and bullets are
found only outside them. A comment that opens on a heading line and runs into
the section still hides what it covers. Standard library only.
"""
from dataclasses import dataclass
import re

COMMENT = re.compile(r"<!--.*?(?:-->|\Z)", re.S)
HEADING = re.compile(r"(?m)^## (.*)$")
NAME = re.compile(r"\[([^\]]+)\]")
BULLET = re.compile(r"[-*] ")
FENCE = re.compile(r" {0,3}(`{3,}|~{3,})")


def strip_comments(text):
    """`text` without HTML comments: for text that is not a changelog, such as a PR body."""
    return COMMENT.sub("", text)


@dataclass(frozen=True)
class Section:
    name: str | None
    heading: int  # offset of the `## ` line
    start: int  # offset of the body, after the heading line
    end: int


@dataclass(frozen=True)
class Entry:
    text: str  # the visible text, without the bullet marker
    citation: str | None  # the content of the trailing comment, if any


def comment_opener(line, column):
    """Where the next `<!--` outside inline code starts in `line`, or -1. A
    backtick run opens code that the next run of the same length closes; an
    unmatched run is literal, as in CommonMark."""
    index = column
    while index < len(line):
        if line[index] == "`":
            run = len(line) - len(line[index:].lstrip("`"))
            close = re.compile(rf"(?<!`){'`' * run}(?!`)").search(line, index + run)
            index = close.end() if close else index + run
        elif line.startswith("<!--", index):
            return index
        else:
            index += 1
    return -1


class Changelog:
    def __init__(self, text):
        self.text = text.replace("\r\n", "\n")
        self.comments = []  # (start, end, closed)
        self.fences = []  # (start, end) of each fenced block, its fence lines included
        masked = list(self.text)
        opened, fence, fence_start, offset = None, None, 0, 0
        for line in self.text.split("\n"):
            if fence is not None:
                masked[offset:offset + len(line)] = " " * len(line)
                if re.fullmatch(rf" {{0,3}}{re.escape(fence[0])}{{{len(fence)},}}\s*", line):
                    self.fences.append((fence_start, offset + len(line)))
                    fence = None
            elif opened is None and (match := FENCE.match(line)):
                fence, fence_start = match[1], offset
                masked[offset:offset + len(line)] = " " * len(line)
            else:
                column = 0
                while True:
                    if opened is None:
                        found = comment_opener(line, column)
                        if found < 0:
                            break
                        opened, column = offset + found, found + 4
                    else:
                        found = line.find("-->", column)
                        if found < 0:
                            break
                        self.comments.append((opened, offset + found + 3, True))
                        opened, column = None, found + 3
            offset += len(line) + 1
        if opened is not None:
            self.comments.append((opened, len(self.text), False))
        if fence is not None:
            self.fences.append((fence_start, len(self.text)))
        for start, end, _ in self.comments:
            masked[start:end] = [character if character == "\n" else " " for character in self.text[start:end]]
        self.masked = "".join(masked)
        headings = list(HEADING.finditer(self.masked))
        self.sections = []
        for index, heading in enumerate(headings):
            end = headings[index + 1].start() if index + 1 < len(headings) else len(self.text)
            name = NAME.match(heading[1])
            self.sections.append(Section(name[1] if name else None, heading.start(),
                                         min(heading.end() + 1, end), end))

    def section(self, name):
        """The one `## [name]` section, or None. Two are an error: no tool may
        silently pick one."""
        found = [section for section in self.sections if section.name == name]
        if len(found) > 1:
            raise ValueError(f"CHANGELOG.md has {len(found)} ## [{name}] sections")
        return found[0] if found else None

    def body(self, section):
        return self.text[section.start:section.end]

    def visible(self, section, code=True):
        """The section body as readers see it: without its comments, and
        without its fenced code blocks unless `code`."""
        hidden = sorted([(start, end) for start, end, _ in self.comments] + ([] if code else self.fences))
        parts, position = [], section.start
        for start, end in hidden:
            if end <= section.start or start >= section.end:
                continue
            parts.append(self.text[position:max(start, position)])
            position = max(position, min(end, section.end))
        parts.append(self.text[position:section.end])
        return "".join(parts)

    def section_comments(self, section):
        """The contents of the closed comments that open in the section or on
        its heading line. An unclosed comment hides text but records nothing."""
        return [self.text[start:end].removeprefix("<!--").removesuffix("-->")
                for start, end, closed in self.comments if closed and section.heading <= start < section.end]

    def entries(self, section):
        """The top-level `- ` or `* ` bullets outside comments and code, each
        with its indented continuation lines, its visible text and the content
        of the comment that ends it."""
        spans, current, offset = [], None, section.start
        for line in self.masked[section.start:section.end].split("\n"):
            end = offset + len(line)
            if BULLET.match(line):
                current = [offset, end]
                spans.append(current)
            elif current is not None and line.strip() and line[:1].isspace():
                current[1] = end
            else:
                current = None
            offset = end + 1
        found = []
        for start, end in spans:
            text = " ".join(self.masked[start + 2:end].split())
            stop = len(self.text[:end].rstrip())
            trailing = [self.text[open_:close].removeprefix("<!--").removesuffix("-->")
                        for open_, close, closed in self.comments if closed and start <= open_ and close == stop]
            found.append(Entry(text, trailing[0] if trailing else None))
        return found

    def has_entries(self, section):
        """Whether a section has a bullet with visible text."""
        return section is not None and any(entry.text for entry in self.entries(section))
