#!/usr/bin/env python3
"""Check the HarnessOS UI translation catalogs.

Russian source strings are the keys: `I18N.t('Агенты')` and static text nodes
must exist in the English catalog, and every semantic key (time.*, state.*)
must exist in both RU_KEYS and EN_KEYS. Run: python3 scripts/check-i18n.py
"""
import html
import json
import os
import re
import sys

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
WEB = os.path.join(REPO, "crates", "harnessui", "web")
CYR = re.compile(r"[А-Яа-яЁё]")
CALL = re.compile(r"I18N\.t\(\s*(['\"])((?:\\.|(?!\1).)*)\1")
JS_ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "\\": "\\", "'": "'", '"': '"'}


def unescape_js(text):
    out, i = [], 0
    while i < len(text):
        ch = text[i]
        if ch == "\\" and i + 1 < len(text):
            nxt = text[i + 1]
            out.append(JS_ESCAPES.get(nxt, nxt))
            i += 2
        else:
            out.append(ch)
            i += 1
    return "".join(out)


def catalog():
    source = open(os.path.join(WEB, "i18n.js"), encoding="utf-8").read()
    match = re.search(r"const EN = (\{.*?\n\});", source, re.S)
    if not match:
        raise SystemExit("i18n.js: EN catalog not found")
    return json.loads(match.group(1)), source


def semantic_keys(source, name):
    block = re.search(r"const %s = \{(.*?)\n  \};" % name, source, re.S)
    if not block:
        raise SystemExit("i18n.js: %s not found" % name)
    return set(re.findall(r"'([^']+)'\s*:", block.group(1)))


def app_keys():
    source = open(os.path.join(WEB, "app.js"), encoding="utf-8").read()
    return {unescape_js(match.group(2)) for match in CALL.finditer(source)}


def html_strings():
    source = open(os.path.join(WEB, "index.html"), encoding="utf-8").read()
    texts = {html.unescape(value).strip() for value in re.findall(r">([^<>]+)<", source)}
    attrs = {
        value
        for value in re.findall(r'(?:placeholder|title|aria-label|alt)="([^"]*)"', source)
    }
    return {value for value in texts | attrs if CYR.search(value)}


def main():
    en, source = catalog()
    ru_keys = semantic_keys(source, "RU_KEYS")
    en_keys = semantic_keys(source, "EN_KEYS")
    used = app_keys()
    static = html_strings()
    errors, warnings = [], []

    for key in sorted(used | static):
        if key in ru_keys or key in en_keys:
            continue
        if key not in en:
            errors.append("missing translation: %r" % key)
    for key in sorted(ru_keys - en_keys):
        errors.append("semantic key missing in EN_KEYS: %r" % key)
    for key in sorted(en_keys - ru_keys):
        errors.append("semantic key missing in RU_KEYS: %r" % key)
    for key in sorted(en):
        if key not in used and key not in static and key not in (ru_keys | en_keys):
            warnings.append("stale catalog entry: %r" % key)

    print("catalog: %d, dynamic: %d, static: %d" % (len(en), len(used), len(static)))
    for warning in warnings:
        print("WARN", warning)
    for error in errors:
        print("ERROR", error)
    if errors:
        sys.exit(1)


if __name__ == "__main__":
    main()
