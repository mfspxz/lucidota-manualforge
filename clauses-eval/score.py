#!/usr/bin/env python3
"""Score `mf clauses` extraction against the hand-labeled corpus.

Usage: python3 score.py [path-to-mf-binary]
Re-runs the extractor on all four documents, joins labels by
(doc, section, verbatim span), and reports per-type precision/recall.
Abstentions (UNCLASSIFIED / CONFLICT predictions on gold-typed units)
count as misses for recall and are also reported separately — they are
the extractor declining to type, which is a different failure from a
wrong type. Gold NONE units are not clauses: predicting any type on
one is a false positive for that type; predicting UNCLASSIFIED or
CONFLICT on one is a correct rejection.
"""
import csv
import json
import subprocess
import sys
from collections import Counter, defaultdict

MF = sys.argv[1] if len(sys.argv) > 1 else "target/debug/mf"
DOCS = {
    "organism": "manuals/composed-organism/MANUAL.md",
    "rfc0000": "../OPERATION-LOUISIANA/src/docs/RFC-0000-ENGINEERING-MASTER-SPEC.md",
    "router": "../OPERATION-LOUISIANA/ROUTER-DESIGN-BRIEF.md",
    "perm01": "../OPERATION-LOUISIANA/PERMISSION01-RESTORATION-PLAN.md",
}
TYPES = ["Definition", "Claim", "Requirement", "Procedure",
         "Prohibition", "Exception", "Acceptance"]
ABSTAIN = {"UNCLASSIFIED", "CONFLICT"}


def norm(s):
    return " ".join(s.split())


labels = []
with open("clauses-eval/labels.tsv") as f:
    lines = [l for l in f if not l.startswith("#")]
for row in csv.DictReader(lines, delimiter="\t"):
    labels.append(row)

pred = {}
for doc, path in DOCS.items():
    out = subprocess.run([MF, "clauses", path], capture_output=True, text=True)
    if out.returncode != 0:
        sys.exit(f"mf clauses failed on {path}: {out.stderr}")
    d = json.loads(out.stdout)
    for c in d["clauses"]:
        pred[(doc, c["section"], norm(c["span"]))] = c

tp, fp, fn = Counter(), Counter(), Counter()
abstained, rejected_ok, missed_units = Counter(), 0, []
confusions = []
joined = 0
for row in labels:
    key = (row["doc"], row["section"], norm(row["span"]))
    c = pred.get(key)
    if c is None:
        missed_units.append(row["id"])
        continue
    joined += 1
    gold, got = row["gold"], c["type"]
    if gold == "NONE":
        if got in ABSTAIN:
            rejected_ok += 1
        else:
            fp[got] += 1
            confusions.append((row["id"], gold, got, c["signals"]))
    elif got == gold:
        tp[gold] += 1
    elif got in ABSTAIN:
        abstained[gold] += 1
        fn[gold] += 1
        confusions.append((row["id"], gold, got, c["signals"]))
    else:
        fp[got] += 1
        fn[gold] += 1
        confusions.append((row["id"], gold, got, c["signals"]))

print(f"labeled units: {len(labels)}  joined to extractor output: {joined}  "
      f"segmentation misses: {len(missed_units)} {missed_units}")
print(f"gold NONE units correctly rejected (UNCLASSIFIED/CONFLICT): {rejected_ok}")
print()
print(f"{'type':<12} {'gold':>5} {'pred':>5} {'TP':>4} {'FP':>4} {'FN':>4} "
      f"{'abst':>5} {'prec':>6} {'rec':>6}")
support = Counter(r["gold"] for r in labels)
for t in TYPES:
    p = tp[t] / (tp[t] + fp[t]) if tp[t] + fp[t] else float("nan")
    r = tp[t] / (tp[t] + fn[t]) if tp[t] + fn[t] else float("nan")
    print(f"{t:<12} {support[t]:>5} {tp[t] + fp[t]:>5} {tp[t]:>4} {fp[t]:>4} "
          f"{fn[t]:>4} {abstained[t]:>5} {p:>6.2f} {r:>6.2f}")
tot_tp, tot_fp, tot_fn = sum(tp.values()), sum(fp.values()), sum(fn.values())
mp = tot_tp / (tot_tp + tot_fp) if tot_tp + tot_fp else 0
mr = tot_tp / (tot_tp + tot_fn) if tot_tp + tot_fn else 0
print(f"{'MICRO':<12} {sum(support[t] for t in TYPES):>5} {tot_tp + tot_fp:>5} "
      f"{tot_tp:>4} {tot_fp:>4} {tot_fn:>4} {sum(abstained.values()):>5} {mp:>6.2f} {mr:>6.2f}")
print()
print("confusions (id, gold, predicted, signals):")
for cid, gold, got, sigs in confusions:
    print(f"  {cid}  gold={gold:<11} pred={got:<12} signals={','.join(sigs) or '-'}")
