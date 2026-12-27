#!/usr/bin/env python3
"""Makes src/lib/gchat/emoji/<language>.json, the emojis Google Chat's page offers, each with its
name and the words it is found by, from Unicode's own files:

  emoji-test.txt                      https://unicode.org/Public/emoji/latest/emoji-test.txt
  ann-<language>.json, der-<language>.json   CLDR's annotations and annotationsDerived
                                      (cldr-json, cldr-annotations-full and -derived-full)

    python3 -I tools/emoji/make.py <the folder that holds them>

One file per language, a list per tab: [emoji, name, words]. Skin tones are left out, and emojis
newer than MOST, which a system one version back draws as a box. © Unicode, Inc.; Unicode License v3.
"""
import json
import pathlib
import re
import sys

MOST = 15.1
HERE = pathlib.Path(__file__).resolve().parents[2] / "src/lib/gchat/emoji"
LANGUAGES = {"en": "en", "tr": "tr", "de": "de", "es": "es", "ru": "ru", "ja": "ja", "zh": "zh-Hans"}
TABS = ["Smileys & Emotion", "People & Body", "Animals & Nature", "Food & Drink", "Travel & Places", "Activities", "Objects", "Symbols", "Flags"]


def emojis(text):
    tabs, group = {tab: [] for tab in TABS}, None
    for line in text.splitlines():
        if line.startswith("# group: "):
            group = line[9:]
        found = re.match(r"([0-9A-F ]+?)\s*; fully-qualified\s*# (\S+) E([0-9.]+) (.*)", line)
        if found and group in tabs and float(found[3]) <= MOST and "skin tone" not in found[4]:
            tabs[group].append((found[2], found[4]))
    return tabs


def main(folder):
    tabs = emojis((folder / "emoji-test.txt").read_text())
    for code, language in LANGUAGES.items():
        known = {}
        for name, key in (("ann", "annotations"), ("der", "annotationsDerived")):
            known.update(json.loads((folder / f"{name}-{code}.json").read_text())[key]["annotations"])
        out = []
        for tab in TABS:
            row = []
            for emoji, english in tabs[tab]:
                said = known.get(emoji) or known.get(emoji.replace("\ufe0f", "")) or {}
                name = (said.get("tts") or [english])[0]
                words = [word for word in said.get("default", []) if word != name]
                row.append([emoji, name, " ".join(words)])
            out.append(row)
        (HERE / f"{language}.json").write_text(json.dumps(out, ensure_ascii=False, separators=(",", ":")) + "\n")
        print(language, sum(map(len, out)))


main(pathlib.Path(sys.argv[1]))
