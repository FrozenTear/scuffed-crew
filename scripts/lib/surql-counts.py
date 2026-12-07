#!/usr/bin/env python3
"""Count records in a SurrealDB 3.2.3 HTTP /export file.

The file is tokenized first. Strings and comments are single tokens, so a
stored note such as 'try INSERT [ 1, 2, 3 ] here' is not a statement.
Statements are then read in order. A '-- TABLE DATA:' comment that does not
name one identifier fails the run.
"""

import json
import sys

IDENT_CHARS = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_")


class ExportError(Exception):
    pass


def tokenize(text):
    tokens = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        if ch.isspace():
            j = i + 1
            while j < n and text[j].isspace():
                j += 1
            tokens.append(("ws", text[i:j]))
            i = j
            continue
        if ch == "-" and i + 1 < n and text[i + 1] == "-":
            j = text.find("\n", i)
            if j < 0:
                j = n
            tokens.append(("comment", text[i:j]))
            i = j
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            j = text.find("*/", i + 2)
            if j < 0:
                raise ExportError("unterminated block comment in the export")
            tokens.append(("comment", text[i : j + 2]))
            i = j + 2
            continue
        if ch in "'\"":
            tokens.append(("string", _read_string(text, i)))
            i += len(tokens[-1][1])
            continue
        if ch in "{}[](),;":
            tokens.append(("punct", ch))
            i += 1
            continue
        if ch == "`":
            j = i + 1
            while j < n and text[j] != "`":
                if text[j] == "\\":
                    j += 2
                    continue
                j += 1
            if j >= n:
                raise ExportError("unterminated identifier in the export")
            tokens.append(("ident", text[i + 1 : j]))
            i = j + 1
            continue
        j = i + 1
        while j < n and (text[j].isalnum() or text[j] in "_:"):
            j += 1
        if j == i + 1 and not text[i].isalnum() and text[i] != "_":
            tokens.append(("other", ch))
            i += 1
            continue
        tokens.append(("ident", text[i:j]))
        i = j
    return tokens


def _read_string(text, i):
    quote = text[i]
    j = i + 1
    n = len(text)
    while j < n:
        if text[j] == "\\":
            j += 2
            continue
        if quote == "'" and text[j] == "'" and j + 1 < n and text[j + 1] == "'":
            j += 2
            continue
        if text[j] == quote:
            return text[i : j + 1]
        j += 1
    raise ExportError("unterminated string in the export")


def _is_ident_name(value):
    if not value or value[0].isdigit():
        return False
    return all(ch in IDENT_CHARS for ch in value)


def _next_significant(tokens, i):
    while i < len(tokens) and tokens[i][0] in ("ws", "comment"):
        i += 1
    return i


def _table_data_name(comment):
    body = comment[2:].strip()
    if not body.upper().startswith("TABLE DATA:"):
        return None
    rest = body.split(":", 1)[1].strip()
    if not _is_ident_name(rest):
        raise ExportError("TABLE DATA header cannot be parsed: " + comment.strip())
    return rest


def _count_array(tokens, start):
    """start points at '['. Return (count, index after the matching ']')."""
    if tokens[start] != ("punct", "["):
        raise ExportError("expected an insert array")
    i = start + 1
    depth_bracket = 1
    depth_brace = 0
    count = 0
    while i < len(tokens):
        kind, val = tokens[i]
        if kind in ("ws", "comment", "string"):
            i += 1
            continue
        if kind == "punct" and val == "[":
            depth_bracket += 1
        elif kind == "punct" and val == "]":
            depth_bracket -= 1
            if depth_bracket == 0:
                return count, i + 1
        elif kind == "punct" and val == "{":
            if depth_bracket == 1 and depth_brace == 0:
                count += 1
            depth_brace += 1
        elif kind == "punct" and val == "}":
            if depth_brace == 0:
                raise ExportError("unbalanced brace in an insert array")
            depth_brace -= 1
        i += 1
    raise ExportError("unterminated insert array")


def count_tables(text):
    tokens = tokenize(text)
    tables = {}
    current = None
    i = 0
    while i < len(tokens):
        kind, val = tokens[i]
        if kind == "comment":
            name = _table_data_name(val)
            if name is not None:
                current = name
                tables.setdefault(name, 0)
            i += 1
            continue
        if kind != "ident":
            i += 1
            continue
        word = val.upper()
        if word == "DEFINE":
            j = _next_significant(tokens, i + 1)
            if j < len(tokens) and tokens[j][0] == "ident" and tokens[j][1].upper() == "TABLE":
                j = _next_significant(tokens, j + 1)
                if j < len(tokens) and tokens[j][0] == "ident" and tokens[j][1].upper() == "IF":
                    j = _next_significant(tokens, j + 1)
                    if j < len(tokens) and tokens[j] == ("ident", "NOT"):
                        j = _next_significant(tokens, j + 1)
                    if j < len(tokens) and tokens[j][0] == "ident" and tokens[j][1].upper() == "EXISTS":
                        j = _next_significant(tokens, j + 1)
                elif j < len(tokens) and tokens[j][0] == "ident" and tokens[j][1].upper() == "OVERWRITE":
                    j = _next_significant(tokens, j + 1)
                if j < len(tokens) and tokens[j][0] == "ident" and _is_ident_name(tokens[j][1]):
                    tables.setdefault(tokens[j][1], 0)
                    i = j + 1
                    continue
        if word == "INSERT":
            j = _next_significant(tokens, i + 1)
            if j < len(tokens) and tokens[j][0] == "ident" and tokens[j][1].upper() == "RELATION":
                j = _next_significant(tokens, j + 1)
            if j < len(tokens) and tokens[j] == ("punct", "["):
                if current is None:
                    raise ExportError("INSERT is outside a TABLE DATA section")
                added, j = _count_array(tokens, j)
                tables[current] = tables.get(current, 0) + added
                i = j
                continue
        i += 1
    return tables


def main():
    path = sys.argv[1]
    with open(path, "r", encoding="utf-8", errors="replace") as handle:
        try:
            tables = count_tables(handle.read())
        except ExportError as exc:
            raise SystemExit(str(exc)) from exc
    json.dump(tables, sys.stdout, sort_keys=True)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main()
