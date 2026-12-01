# ManualForge — Law-of-Root Manuals for Every Repo

Every repo gets a **living manual** modeled on the Law of Root (Cole Wehrle):
numbered sections (`1`, `1.1`, `1.1.1`), each one individually addressable —
by API, by MCP, and by human eyes — with cross-references (`→ 3.2`) that
resolve like law citations. The manual is a **graph first**: sections are
nodes, parent/child and see-also links are edges. Markdown, HTML, JSON, and
MCP are just views over the same graph.

## The Law (conventions)

1. **Numbered address.** Every section has a dotted address: `1`, `2.3`, `4.1.2`.
   Addresses are stable. Never renumber — append new sections, mark old ones
   superseded with a pointer (`→ 5.4`).
2. **One claim per section.** A section states one thing and its evidence.
   Subsections carry the detail.
3. **Citations, not repetition.** Reference another section with `→ 2.3`
   instead of restating it. The graph resolves the link in every view.
4. **Every view from one graph.** `graph.json` is the source of truth.
   `index.html` (human), `/api/section/{id}` (API), and MCP tools all read it.
5. **Machine-checkable.** `mf check` verifies: addresses unique, parents exist,
   every `→ xref` resolves, no orphan sections (except `1`).

## Source format

`MANUAL.md` in the repo root. Headings carry the address:

```markdown
# 1 Overview
Body text. Details live in → 1.1.

## 1.1 What it does
More detail.
```

`mf init <repo>` scaffolds this from the repo itself: README → §1,
install/usage → §2–3, source layout → §4, deps → §5, plus §6 config,
§7 troubleshooting, §8 changelog.

## Tool

```
mf init <repo-dir>    scan repo, scaffold MANUAL.md
mf build              MANUAL.md → manual/graph.json + manual/index.html
mf check              verify the law (unique addrs, resolved xrefs, no orphans)
mf serve [port]       HTTP: / (human)  /api/sections  /api/section/{id}
                      /api/graph  /api/search?q=
mf mcp                MCP server on stdio: get_section, list_sections,
                      search_sections, get_children
```

## MCP tools

- `get_section(id)` → {id, title, body, parent, children, xrefs}
- `list_sections` → [{id, title, level}]
- `search_sections(query)` → ranked [{id, title, snippet}]
- `get_children(id)` → child sections

## Views

- **Human:** `index.html` — TOC sidebar, deep links (`#2.3`), xref links resolve.
- **API:** JSON per section; `/api/graph` gives nodes + edges for graph UIs.
- **MCP:** any agent reads any section by address.

## Index & reader (2026-10-10)

- `mf index <repos-root>` scans every `MANUAL.md` below root → `index.json`
  (all sections, repo-scoped) + `reader.html` (self-contained, zero deps).
- `mf serve` in a directory with `index.json` becomes the **reader**: `/`
  serves the reader UI (manual switcher, full-text search across ALL manuals),
  `/api/index` serves the whole graph. One app that reads everything.
- `mf init external:<name>` scaffolds the standardized third-party manual:
  §1 overview + official docs link, §2 why we use it, §3 how we use it,
  §4 compatibility notes + version pin, §5 references. Their docs, our law.

## Section metadata (wave 3, task 3.1)

A section may carry a metadata block: `@key: value` directive lines at the
head of its body (the heading idiom extended — structured lines first,
prose after). Recognized keys: `issuer`, `revision`, `prev`, `hash`,
`scope`, `valid`, `status`. `issuer`, `revision`, `hash`, and `status`
(`draft|active|superseded`) are required when a block exists. `@prev` is
the sha256 of the predecessor revision's record (absent iff revision 1);
`@hash` seals the record — id, title, all fields, and body — so editing a
field, the body, or the predecessor link breaks the seal, and `mf check`
refuses it naming the section. `@valid` is `YYYY-MM-DD..YYYY-MM-DD` or
open-ended `YYYY-MM-DD..`.

The manual's version is declared the same way, once, in the preamble
before the first heading: `@version: X`. It is never defaulted.

Manuals without blocks are legacy: they load and check normally, but
`mf check` flags them `UNMIGRATED` / `METADATA UNKNOWN` and their JSON
emits `"version":null` with no `meta` key — absence is marked, never
filled in with plausible values.

## Generated manuals & verdict citations (wave 3, task 3.2)

`mf gen-organism <workspace-root> <out-dir> [YYYY-MM-DD]` generates a
Tier-1 manual from canonical sources (component manifests + doc
headers, the kernel taxonomy, the assurance register, the baseline
harness receipt). Every generated section carries a sealed metadata
block (issuer `manualforge/gen-organism`, revision 1 genesis, validity
one year from the generation date). Generation is deterministic and
self-checking: the emitted manual must pass the same law `mf check`
enforces before it is written.

Citation discipline, enforced by `mf check` for any manual that uses
it: a line beginning `Verdict:` asserts a verdict and must name its
evidence inline — `[evidence: <frozen scenario | named test | harness
receipt>]`. A verdict line without a citation is a violation naming
its section. Statements the generator cannot cite are emitted as
`UNVERIFIED:` notes — present, flagged, asserting nothing. `mf index`
carries section metadata in its per-section records (additive; absent
stays absent).

## Signing & verify-at-load (wave 3, task 3.3; register I12)

Manuals are signed in the estate's wsign scheme (wsig1, Ed25519 —
proof-ledger/rs/src/wsign.rs): a detached sidecar `<file>.sig` holding
`wsig1:<key_id>:<sig_hex>` over the file's exact bytes, key_id = first
16 hex of SHA-256(pubkey bytes). mf implements signing and verification
itself, std-only (RFC 8032 from scratch: SHA-512, radix-2^51 field
arithmetic, extended Edwards coordinates), validated against the RFC
8032 test vector and differentially against the estate's ed25519-dalek
tooling (`pl wsign`) in both directions.

Key discipline is the estate's, unchanged: the private seed (32-byte
hex) lives at `$WSIG_KEY` or `~/workspace/keys/WSIG_KEY` and is
operator-held; the pubkey hex lives at `$WSIG_PUBKEY` or
`~/workspace/proof-ledger/WSIG_PUBKEY`. `mf sign` takes `--key <path>`
(default: the estate key path) — it invents no key store or format.

Verify-at-load: every load path (`check`, `build`, `serve`, MCP) runs
the gate in `load_manual`. Sidecar present → the signature must verify
against the estate pubkey (key_id must match) or the load is REFUSED
with `SIGNATURE INVALID for MANUAL.md: <reason>` on stderr and exit 1 —
never warned-and-loaded. No sidecar → the manual loads and `mf check`
flags it `UNSIGNED` (same discipline as `UNMIGRATED`: absence is
marked, never assumed). `mf verify <file>` exposes the same check for
any artifact.

`mf sign [file] [--key <path>] [--manifest <capability-manifest>]
[--desc <text>] [--pubkey-out <path>] [--skip-release]`:

1. writes `<file>.sig`;
2. records the signature in the wsign manifest (`$WSIG_MANIFEST` or
   ~/workspace/proof-ledger/signatures/manifest.jsonl) with the estate's
   guarded append (flock, newline repair, single write, fsync,
   read-back verify);
3. writes the release record `<file>.release.json`: the manual's
   sha256, the source (capability) manifest's sha256 (or explicit
   `null` when none was given — never fabricated), key_id, the manual's
   signature, its declared version, and `prev_release_sha256` chaining
   it to the previous release record. The record is written in PL
   Canonical JSON v1 byte discipline, signed with the same key (own
   sidecar), and its signing is manifest-recorded too.

Why the release record is a signed file and not a Proof Ledger append
(deviation from the design's first preference, proven 2026-12-01): PL's
audit fold has a closed record-kind vocabulary
(claim/assertion/verification/checkpoint/repair, model.rs) with
claim-protocol semantics; `pl status` over a ledger carrying a foreign
kind fails the whole audit (`unknown record kind "manual_release"`).
Appending from mf would poison the canonical chain for every other
reader. The file's fields map 1:1 onto an appended record if PL ever
grows a foreign-record kind.

## Typed clause extraction (wave 3, task 3.4; register I03)

`mf clauses <path>` (a MANUAL.md, a manual directory, or any markdown
policy document) emits one JSON object: every candidate unit in the
document — sentences, bullet items, numbered items — typed as one of
Definition / Claim / Requirement / Procedure / Prohibition /
Exception / Acceptance (the GNCI list; no other types), or landed in
UNCLASSIFIED (no usable signal) or CONFLICT (competing strong
signals). Each clause carries its section address (manual section id,
or heading address for generic markdown), 1-based source line,
verbatim span, and the signals that fired. Nothing is force-typed.

The extractor is deterministic surface patterns only — modal verbs
with negation binding ("must not" is a Prohibition, not a
Requirement), imperative forms, definitional copulas and formula
heads, exception qualifiers (an exception qualifying a norm types the
unit Exception), backticked test references and thresholds for
Acceptance, and the manual's own markers (`Verdict:` / a real
`[evidence: ...]` citation type a unit Claim; an `UNVERIFIED:` note
asserts nothing and is never a clause). Code fences and table rows
are not prose and are skipped. There are no inference calls.

Measured, not asserted: `clauses-eval/` holds the hand-labeled
ground-truth corpus (131 units across the organism manual and three
Louisiana policy documents, labeled blind to predictions), the scorer
(`score.py`), and `RESULTS.md` with per-type precision/recall for
every extractor revision. The honest headline at delivery: Claim and
Definition type usefully; Requirement and Acceptance recall is poor
(normative text in these corpora usually carries no modal or
criterion surface); Procedure has almost no support in the sample;
Exception has none. Those limits are the input to the task 3.5
compiler, which must treat UNCLASSIFIED/CONFLICT as compile-time
questions, not as silently-typed clauses.
