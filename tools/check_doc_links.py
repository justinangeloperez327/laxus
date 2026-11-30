#!/usr/bin/env python3
"""Fail on relative Markdown links that point at files that don't exist."""
import pathlib, re, sys

root = pathlib.Path(__file__).resolve().parent.parent
files = [root / "README.md", root / "PLAN.md", *root.glob("docs/**/*.md")]
link = re.compile(r"\]\(([^)#\s]+)(#[^)]*)?\)")
broken = []
for md in files:
    text = md.read_text(encoding="utf-8")
    for target, _ in link.findall(text):
        if re.match(r"^[a-z]+:", target):  # http:, https:, mailto:
            continue
        if not (md.parent / target).resolve().exists():
            broken.append(f"{md.relative_to(root)}: {target}")
for b in broken:
    print("broken link:", b)
sys.exit(1 if broken else 0)
