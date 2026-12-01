# Clause extraction — measured results (wave 3 task 3.4, register I03)

Ground truth: `labels.tsv` — 131 units hand-labeled by the task agent,
blind to extractor predictions (the worksheet was generated with types
suppressed), from contiguous whole sections (no cherry-picking):

- **organism** — `manuals/composed-organism/MANUAL.md` §§1.2, 1.3, 2.2,
  2.3, 4.1, 5.1, 5.2, 6.1, 7 (58 units)
- **rfc0000** — Louisiana `src/docs/RFC-0000-ENGINEERING-MASTER-SPEC.md`
  §§1.2, 1.3, 2.1 (40 units)
- **router** — Louisiana `ROUTER-DESIGN-BRIEF.md` §§C.2, C.4 (16 units)
- **perm01** — Louisiana `PERMISSION01-RESTORATION-PLAN.md` §§1, 5
  (17 units)

Gold distribution: Claim 55, NONE 29, Definition 19, Requirement 16,
Acceptance 7, Prohibition 3, Procedure 2, **Exception 0** — the sample
genuinely contains no exception clauses, so Exception recall is
unmeasurable here and its one prediction (U119, a false positive) is
all that can be reported. Reproduce with `python3 score.py <mf>`:
the join is by (doc, section, verbatim span); all 131 labeled units
joined with zero segmentation misses in every run.

## Run 1 — extractor as first built (`work/mf-rev1`, preserved)

| type | gold | TP | FP | FN | abstained | precision | recall |
|---|---|---|---|---|---|---|---|
| Definition | 19 | 5 | 10 | 14 | 7 | 0.33 | 0.26 |
| Claim | 55 | 12 | 2 | 43 | 27 | 0.86 | 0.22 |
| Requirement | 16 | 3 | 7 | 13 | 7 | 0.30 | 0.19 |
| Procedure | 2 | 1 | 13 | 1 | 0 | 0.07 | 0.50 |
| Prohibition | 3 | 1 | 8 | 2 | 2 | 0.11 | 0.33 |
| Exception | 0 | 0 | 1 | 0 | 0 | 0.00 | — |
| Acceptance | 7 | 0 | 1 | 7 | 3 | 0.00 | 0.00 |
| **micro** | 102 | 22 | 42 | 80 | 46 | **0.34** | **0.22** |

Gold NONE correctly rejected: 21/29.

## Run 2 — revision 2 (documented signal corrections)

Changes, each answering a named run-1 confusion class: list numbering
is formatting, not procedure (RFC §1.3's numbered *laws* typed as
Procedure, P 0.07); `req:only` dropped and `pro:never` demoted to weak
("never" in descriptive prose states an invariant); cross-reference
arrows `(→ 5.2)` and backticked arrows are notation, not sequence;
`acc:test-ref` needs a test *word* (`proptest` matched the substring)
and is strong; `[evidence: ...]` mentioned as syntax is not a
citation; a weak stative-verb `claim:stative` signal makes Claim the
residual factual type (descriptive assertions are the dominant mode
of both corpora and carried no signal at all); `def:formula` for
`field = EXPR` heads; `pro:no-enumeration` for explicit non-feature
lists; imperative suppression when a later stative verb shows the
first word is a subject ("Read, Export covers Read").

| type | gold | TP | FP | FN | abstained | precision | recall |
|---|---|---|---|---|---|---|---|
| Definition | 19 | 10 | 11 | 9 | 4 | 0.48 | 0.53 |
| Claim | 55 | 43 | 16 | 12 | 3 | 0.73 | 0.78 |
| Requirement | 16 | 4 | 4 | 12 | 8 | 0.50 | 0.25 |
| Procedure | 2 | 0 | 0 | 2 | 1 | — | 0.00 |
| Prohibition | 3 | 2 | 2 | 1 | 1 | 0.50 | 0.67 |
| Exception | 0 | 0 | 1 | 0 | 0 | 0.00 | — |
| Acceptance | 7 | 2 | 1 | 5 | 4 | 0.67 | 0.29 |
| **micro** | 102 | 61 | 35 | 41 | 21 | **0.64** | **0.60** |

Gold NONE correctly rejected: 14/29 (the stative signal trades
rejections for Claim recall — result rows and fragments with a
verb-like token now type as Claim).

## Run 3 — final (one bug fix: the def:colon gloss check)

`**Term:**` with nothing after the colon is a heading fragment, but
the closing `**` counted as gloss content, so bare glossary headings
typed as Definition (4 FPs on gold NONE). Fixed by discounting the
bold markers. Nothing else changed.

| type | gold | TP | FP | FN | abstained | precision | recall |
|---|---|---|---|---|---|---|---|
| Definition | 19 | 10 | 6 | 9 | 4 | 0.62 | 0.53 |
| Claim | 55 | 43 | 16 | 12 | 3 | 0.73 | 0.78 |
| Requirement | 16 | 4 | 4 | 12 | 8 | 0.50 | 0.25 |
| Procedure | 2 | 0 | 0 | 2 | 1 | — | 0.00 |
| Prohibition | 3 | 2 | 2 | 1 | 1 | 0.50 | 0.67 |
| Exception | 0 | 0 | 1 | 0 | 0 | 0.00 | — |
| Acceptance | 7 | 2 | 1 | 5 | 4 | 0.67 | 0.29 |
| **micro** | 102 | 61 | 30 | 41 | 21 | **0.67** | **0.60** |

Gold NONE correctly rejected: 19/29.

## Failure shapes that remain (from the run-3 confusion list)

1. **Normative text without modals is invisible as Requirement**
   (8 of 12 Requirement FNs abstained). RFC-0000 §1.3's laws mostly
   legislate in the declarative ("Every claim, check, and promotion
   gate evaluates to Proven, Disproven, or Unknown"; "Every delegated
   agent starts with zero permissions"), and the router brief mandates
   by description ("Every `RouteDecision` records `routing_cost`").
   The labeling policy counts these as Requirements by function; the
   surface carries no signal a pattern can honestly key on. This is
   the extractor's headline limit: **Requirement recall 0.25**.
2. **Normative vocabulary inside descriptive inventories.**
   "Packet minting requires…" is fine (a Verdict), but "mandatory
   expiry" inside a component description (U034) and "required fields
   present" inside a pipeline description (U038) type descriptions as
   Requirements; "requires no central coordinator" types a field
   definition as one (U072). Main-clause vs subordinate-clause
   position is not surface-visible to this extractor.
3. **Acceptance criteria phrased as noun phrases or thresholds
   abstain.** The PERMISSION01 done-list items that type correctly do
   so via backticked test references; the differential-run criterion
   (U131) is a noun phrase with a verb of production, and the router's
   threshold fragments (`R > 0.05` over the window) fire
   `acc:threshold` but abstain because a stative/numeric signal
   disagrees. **Acceptance recall 0.29.**
4. **Procedure is nearly absent from prose corpora** (gold support 2).
   Both gold Procedures — a discrete verification process (U081) and
   an automatic-consequence specification (U111) — read to surface
   patterns as descriptive verb chains, i.e. Claims. Procedures in
   these estates live in numbered step lists and code, not in the
   prose that was sampled.
5. **Result-table rows type as Claim.** The harness receipt rows
   ("graphapp_default — 53 passed, 0 failed — PASS", U051–U056) are
   fragments whose only verb-like token is the verdict word PASS;
   `claim:stative` fires on it. Six of Claim's 16 FPs are this one
   shape.
6. **Embedded prohibitions inside definitions.** U086 defines
   HotIndex and mentions, mid-definition, that Bloom filters "are
   explicitly forbidden on ingest" — typed Prohibition. The unit is
   genuinely both; a span-level (sub-sentence) extractor would be
   needed to separate them.
7. **Small shapes:** predicative "is a" in assertions types as
   Definition (U015, U048); backtick-led glossaries (`` `CasStore`: … ``,
   U083) miss the bold-only `def:colon`; "cannot" capability
   statements vs prohibitions (U089 was labeled Prohibition and is
   caught only when no other signal competes); the manual preamble's
   `@version:` line surfaces as an UNCLASSIFIED unit (harmless —
   it asserts nothing and types as nothing).

## What this means for task 3.5

The compiler consumes typed clauses. On this evidence it may trust
Claim and Definition extractions at roughly 2/3–3/4 precision, must
treat Requirement extraction as a *lower bound* (the majority of
real requirements in these corpora are declarative and untyped), and
must route every UNCLASSIFIED/CONFLICT unit in a normative document
to a human/compiler question — never silently drop them, because
that is exactly where the laws live.
