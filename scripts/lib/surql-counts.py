#!/usr/bin/env python3
"""Count records in a SurrealDB 3.2.3 HTTP /export file.

The file is tokenized first. Strings and comments are single tokens, so a
stored note such as 'try INSERT [ 1, 2, 3 ] here' is not a statement.
Statements are then read in order. INSERT counts only at a statement start
inside a '-- TABLE DATA:' section, including INSERT IGNORE and INSERT
RELATION. A data section ends at the next '-- TABLE:' header. DEFINE
statements are skipped to their semicolon, so an INSERT inside a DEFINE
EVENT or DEFINE FUNCTION is not a row. Any other statement inside a data
section fails the run. A '-- TABLE DATA:' comment that does not name one
identifier fails the run.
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


def _header_kind(comment):
    """Return ('data', name), ('schema', name), or None.

    '-- TABLE DATA:' starts a data section. '-- TABLE:' ends one. A data
    header that is not a single identifier fails the run.
    """
    body = comment[2:].strip()
    upper = body.upper()
    if upper.startswith("TABLE DATA:"):
        rest = body.split(":", 1)[1].strip()
        if not _is_ident_name(rest):
            raise ExportError("TABLE DATA header cannot be parsed: " + comment.strip())
        return ("data", rest)
    if upper.startswith("TABLE:"):
        rest = body.split(":", 1)[1].strip().split()
        name = rest[0] if rest else ""
        if not _is_ident_name(name):
            raise ExportError("TABLE header cannot be parsed: " + comment.strip())
        return ("schema", name)
    return None


def _skip_statement(tokens, start):
    """Return the index after the statement's terminating semicolon.

    Brace, bracket, and parenthesis depth are tracked. A semicolon inside
    them, or inside a string token, does not end the statement.
    """
    depth_brace = 0
    depth_bracket = 0
    depth_paren = 0
    i = start
    while i < len(tokens):
        kind, val = tokens[i]
        if kind == "punct":
            if val == "{":
                depth_brace += 1
            elif val == "}":
                if depth_brace == 0:
                    raise ExportError("unbalanced brace in a statement")
                depth_brace -= 1
            elif val == "[":
                depth_bracket += 1
            elif val == "]":
                if depth_bracket == 0:
                    raise ExportError("unbalanced bracket in a statement")
                depth_bracket -= 1
            elif val == "(":
                depth_paren += 1
            elif val == ")":
                if depth_paren == 0:
                    raise ExportError("unbalanced parenthesis in a statement")
                depth_paren -= 1
            elif val == ";" and depth_brace == 0 and depth_bracket == 0 and depth_paren == 0:
                return i + 1
        i += 1
    raise ExportError("unterminated statement in the export")


def _note_define_table(tokens, start, tables):
    """Record a DEFINE TABLE name at zero rows. Other DEFINE kinds are ignored."""
    j = _next_significant(tokens, start + 1)
    if j >= len(tokens) or tokens[j][0] != "ident" or tokens[j][1].upper() != "TABLE":
        return
    j = _next_significant(tokens, j + 1)
    if j < len(tokens) and tokens[j][0] == "ident" and tokens[j][1].upper() == "IF":
        j = _next_significant(tokens, j + 1)
        if j < len(tokens) and tokens[j][0] == "ident" and tokens[j][1].upper() == "NOT":
            j = _next_significant(tokens, j + 1)
        if j < len(tokens) and tokens[j][0] == "ident" and tokens[j][1].upper() == "EXISTS":
            j = _next_significant(tokens, j + 1)
    elif j < len(tokens) and tokens[j][0] == "ident" and tokens[j][1].upper() == "OVERWRITE":
        j = _next_significant(tokens, j + 1)
    if j < len(tokens) and tokens[j][0] == "ident" and _is_ident_name(tokens[j][1]):
        tables.setdefault(tokens[j][1], 0)


def _consume_insert(tokens, start):
    """start points at INSERT. Return (count, index after the statement)."""
    j = _next_significant(tokens, start + 1)
    seen_ignore = False
    seen_relation = False
    while j < len(tokens) and tokens[j][0] == "ident":
        word = tokens[j][1].upper()
        if word == "IGNORE" and not seen_ignore:
            seen_ignore = True
            j = _next_significant(tokens, j + 1)
            continue
        if word == "RELATION" and not seen_relation:
            seen_relation = True
            j = _next_significant(tokens, j + 1)
            continue
        break
    if j >= len(tokens) or tokens[j] != ("punct", "["):
        raise ExportError("INSERT is not an array")
    added, j = _count_array(tokens, j)
    j = _next_significant(tokens, j)
    if j < len(tokens) and tokens[j] == ("punct", ";"):
        j += 1
    return added, j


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
        if kind == "ws":
            i += 1
            continue
        if kind == "comment":
            header = _header_kind(val)
            if header is not None:
                if header[0] == "data":
                    current = header[1]
                    tables.setdefault(current, 0)
                else:
                    # '-- TABLE:' starts the next table's schema. Its DEFINE
                    # block is not part of the previous data section.
                    current = None
            i += 1
            continue
        if kind == "punct" and val == ";":
            i += 1
            continue
        if kind == "ident" and val.upper() == "DEFINE":
            _note_define_table(tokens, i, tables)
            i = _skip_statement(tokens, i)
            continue
        if kind == "ident" and val.upper() == "INSERT":
            if current is None:
                raise ExportError("INSERT is outside a TABLE DATA section")
            added, i = _consume_insert(tokens, i)
            tables[current] = tables.get(current, 0) + added
            continue
        if current is not None:
            shown = val if kind == "ident" else val
            raise ExportError("unexpected statement in a TABLE DATA section: " + shown)
        i = _skip_statement(tokens, i)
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
