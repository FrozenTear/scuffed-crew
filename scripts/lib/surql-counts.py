#!/usr/bin/env python3
"""Count records in a SurrealDB 3.2.3 HTTP /export file.

The exporter writes a section per table:

    -- TABLE DATA: member
    INSERT [ { id: member:1, note: 'a ] b' }, { id: member:2 } ];

    -- TABLE DATA: member_of
    INSERT RELATION [ { id: member_of:abc, in: member:1, out: team:1 } ];

It does not write INSERT INTO. Strings are single-quoted and may contain
brackets and quotes. Counts are the top-level records in each section.
"""

import json
import re
import sys

IDENT = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
SECTION = re.compile(r"(?m)^-- TABLE DATA:\s+([A-Za-z_][A-Za-z0-9_]*)\s*$")
DEFINE = re.compile(
    r"(?m)^DEFINE TABLE(?:\s+IF\s+NOT\s+EXISTS|\s+OVERWRITE)?\s+`?([A-Za-z_][A-Za-z0-9_]*)`?"
)


def _skip_string(text, i):
    quote = text[i]
    i += 1
    while i < len(text):
        if text[i] == "\\":
            i += 2
            continue
        if quote == "'" and text[i] == "'" and i + 1 < len(text) and text[i + 1] == "'":
            i += 2
            continue
        if text[i] == quote:
            return i + 1
        i += 1
    raise SystemExit("unterminated string in the export")


def _skip_bracket(text, i):
    open_ch = text[i]
    close_ch = "}" if open_ch == "{" else "]"
    depth = 0
    while i < len(text):
        ch = text[i]
        if ch in "'\"`":
            i = _skip_string(text, i)
            continue
        if ch == open_ch:
            depth += 1
        elif ch == close_ch:
            depth -= 1
            if depth == 0:
                return i + 1
        elif ch in "{[":
            i = _skip_bracket(text, i)
            continue
        i += 1
    raise SystemExit("unterminated bracket in the export")


def _count_array(text, i):
    if text[i] != "[":
        raise SystemExit("expected an insert array")
    i += 1
    count = 0
    while True:
        while i < len(text) and text[i].isspace():
            i += 1
        if i >= len(text):
            raise SystemExit("unterminated insert array")
        if text[i] == "]":
            return count
        count += 1
        if text[i] in "{[":
            i = _skip_bracket(text, i)
        elif text[i] in "'\"`":
            i = _skip_string(text, i)
        else:
            while i < len(text) and text[i] not in ",]":
                i += 1
        while i < len(text) and text[i].isspace():
            i += 1
        if i < len(text) and text[i] == ",":
            i += 1
            continue
        if i < len(text) and text[i] == "]":
            return count
        raise SystemExit("bad insert array")


def _count_inserts(section):
    total = 0
    for match in re.finditer(r"INSERT(?:\s+RELATION)?\s*\[", section):
        total += _count_array(section, match.end() - 1)
    return total


def count_tables(text):
    tables = {}
    for match in DEFINE.finditer(text):
        name = match.group(1)
        if not IDENT.match(name):
            raise SystemExit("refusing unexpected table name in the export")
        tables.setdefault(name, 0)
    sections = list(SECTION.finditer(text))
    for index, match in enumerate(sections):
        name = match.group(1)
        if not IDENT.match(name):
            raise SystemExit("refusing unexpected table name in the export")
        start = match.end()
        end = sections[index + 1].start() if index + 1 < len(sections) else len(text)
        tables[name] = tables.get(name, 0) + _count_inserts(text[start:end])
    return tables


def main():
    path = sys.argv[1]
    with open(path, "r", encoding="utf-8", errors="replace") as handle:
        tables = count_tables(handle.read())
    json.dump(tables, sys.stdout, sort_keys=True)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main()
