# Authored-code comment policy

Do not add explanatory code comments. Prefer clear names and structure; put
rationale, design notes, and usage examples in docs. Do not bulk-remove legacy
comments or Rust doctests. Never rewrite generated code to satisfy this check.

## Commands and validation

Use Node 20+ and the repository-pinned pnpm 10.15.1:

```sh
pnpm install --frozen-lockfile --ignore-scripts
pnpm comments:check
pnpm comments:test
```

The single service-free validation entry point is:

```sh
node scripts/validate-comments.mjs
```

It works from any current directory, prints the candidate SHA, verifies pnpm,
and installs frozen dependencies without lifecycle hooks. It then runs
`pnpm comments:test` and these checked-in regressions from
`.tesselate-regressions/`, in this order:

1. `html-annex-b-comments.mjs`
2. `html-annex-b-statement-comments.mjs`
3. `html-annex-b-empty-baseline.cjs`
4. `comment-closing-tag-prose.cjs`
5. `comment-after-jsx-data.cjs`
6. `comment-masked-string-bypass.cjs`
7. `comment-midline-closing-markers.cjs`

It finishes with `pnpm comments:check` and a `git diff --exit-code` on the
baseline. Scripts 1, 3, 4, 5, 6, and 7 honour `COMMENTS_REGRESSION_SKIP_INSTALL=1`
and reuse that install instead of installing again.
`html-annex-b-statement-comments.mjs` has no skip flag and relies on the gate's
prior frozen install, so run it through this entry point or after a successful
`pnpm install --frozen-lockfile --ignore-scripts`. The gate fails fast and never
updates the baseline or rewrites source. It does not validate gameplay, builds,
engine protocols, browser behavior, or tick performance and starts no services.

The PR `comments-check` job uses that same entry point. Custom Tesselate
validation scripts must call `pnpm comments:check` after dependencies are
available. The destination-chaining gate does this without replacing any of
its existing gates; this tooling gate does not invoke that broader gate.

Failures report `file:line:column`, the comment text, and policy guidance. A new
violation or checker/parser failure exits nonzero. Fix new comments by making
code clear and moving rationale to docs, not by adding a suppression or
refreshing the baseline.

## Coverage

`@ast-grep/cli` is pinned to 0.51.4. Declarative rules in
`scripts/comments/rules.yml` match bundled tree-sitter syntax nodes:

| Extensions | Parser | Nodes |
| --- | --- | --- |
| `.js`, `.jsx`, `.mjs`, `.cjs` | JavaScript (including JSX) | `comment`, `html_comment` |
| `.ts`, `.mts`, `.cts` (including `.d.ts`) | TypeScript | `comment`, `html_comment` |
| `.tsx` | TSX | `comment`, `html_comment` |
| `.rs` | Rust | `line_comment`, `block_comment` |

Rust inner/outer documentation and nested block/doc comments are covered. One
outer nested block is one occurrence. The pinned parser reports JavaScript,
TypeScript, and TSX Annex B HTML-style comments as `html_comment` nodes rather
than `comment` nodes, so the rules match both. Every rule uses only syntax node
kinds; none matches comment text.

### Annex B HTML-style comments

The pinned parser is unreliable around `<!--` and `-->`: it sometimes produces
an `html_comment` node, sometimes drops the comment from the tree entirely, and
sometimes merges the marker into an `ERROR` subtree. Reporting only
`html_comment` nodes therefore misses real comments, while reporting every node
the parser offers also reports comment-like string and JSX data. Detection
instead treats every HTML-style marker token as a candidate and asks two parser
passes whether the token lies in data:

1. The unmasked parse supplies string spans. A separate declarative rule set in
   `scripts/comments/data.yml` matches string, template, regex, JSX
   element/text/attribute nodes for the same grammars.
2. For each file that contains a marker token, the wrapper writes a temporary
   copy under the OS temp directory in which every `<!--` and `-->` token is
   replaced by spaces of the same width, newlines preserved, and parses that
   copy with the same declarative rules. Repository files are never written and
   the temporary directory is removed afterwards. Only JSX spans from this
   masked parse are used, and only to classify parser-recovery residue: a marker
   that the real parse turns into comment-like JSX text becomes a complete JSX
   element once the markers are blanked, which is exactly the shape that cannot
   be distinguished from a real comment in the corrupted tree.
3. A marker in an unmasked string span is data. A marker inside a masked JSX
   span is recovery residue. Any other marker is reported as the raw line from
   the marker to the end of the line, with `file:line:column`, subject to the
   closing-marker bound below.

Masked string spans are ignored on purpose. Masking removes characters that
change tokenization, so the masked parse can invent a template literal that
swallows several later lines, including genuine comments. Those spans describe
the masked copy, not the authored source, so they must never suppress a marker
that the real parse reports as a comment or as nothing at all.

A closing `-->` has two candidate sources. The first is a parser-produced
`html_comment` node, which is reported wherever it occurs; the pinned parser
emits one for `const value = 1; --> note` and `consume(); --> note`, so those
mid-line closers are reported. The second is recovery for a marker the parser
drops; there a closing `-->` counts only when it begins a line apart from
leading spaces or tabs, the Annex B statement shape, because otherwise every
CSS or JSX arrow text `-->` in dropped position would become a false positive.
An opening `<!--` outside data is a candidate with either source, so
`const a = 1; <!-- note` is reported as well.

Verified against the pinned parser: JavaScript ordinary, block, and JSX
expression comments are reported once each even when their text contains a
marker; strings, template literals (including multiline), regex literals, URLs,
JSX attribute strings, JSX text, escaped `&lt;!--`, and Rust raw strings stay
silent. Annex B comments are reported at statement position, before or after an
ordinary JSX statement, inside function, class, and object-literal bodies,
after a semicolon-terminated statement on the same line, and immediately after
JSX attribute or expression data containing a marker, in every JS and TS
extension. Prose quoting markup such as `<!-- keeps </span> balanced -->` is
reported.

Residual undetected shapes are deliberate bounds:

- Comment-like data in JSX text that is not valid JSX cannot be distinguished
  from a parser-recovery artefact and stays silent; for example
  `const x = <div>text <!-- mid --></div>;`. Use `&lt;!--` or an expression
  string for literal text. Valid JSX shapes, including escaped text and
  attribute or expression strings, remain data. The same bound applies once the
  surrounding JSX is itself unrecoverable: a file whose JSX is already broken
  can collapse into one masked element that also covers a later genuine
  comment, so that comment stays silent until the JSX is fixed.
- A closing `-->` that the parser drops and that does not begin a line stays
  silent. Observed dropped shapes are a marker after a block or declaration
  such as `if (ready) { consume(); } --> note`,
  `if (ready) { consume(); }--> note`, `function helper() {} --> note`, and
  `run() --> note` without a semicolon. The parser produces no node for the
  marker and the line-start recovery bound does not reach it, so these are
  silent in every JS/TS extension. Adding a complete statement and semicolon
  before the marker, as in `const value = 1; --> note`, is reported.
- A marker inside a Rust string is data; Rust has no Annex B comment form, so
  Rust is covered only through `line_comment` and `block_comment` nodes.

Tests keep intentional source snippets in strings; test paths are not exempt.
This is a comment-policy check, not a compiler or syntax-validity check.

The wrapper walks the filesystem, including new/untracked and hidden files.
Git tracking, `.gitignore`, `.ignore`, and global ignores do not narrow coverage.
Symlinks outside explicit artifact exclusions fail closed rather than silently
omitting or following authored sources.

Unsupported languages include shell, Python, SQL, CSS, HTML, YAML, JSON/JSONC,
Markdown, protobuf, and WGSL/GLSL; embedded language source inside a JS/Rust
string is also data. No enforcement is claimed for these languages.

### Explicit exclusions

These directory names are reserved for dependency/build/tool artifacts and are
excluded at any depth (do not put authored code there):

```text
.git node_modules .yarn .pnpm-store target .next .turbo
dist .dist build out coverage storybook-static .vercel
```

Only these additional generated outputs are excluded:

- `packages/shared/src/gen/`: protobuf TypeScript from `packages/schemas/buf.gen.yaml`.
- `services/rts-engine/src/pb/`: prost output from `services/rts-engine/build.rs`.
- `packages/content/preload-entity-types.ts`: content generator output.
- `apps/web/next-env.d.ts`: Next.js-generated type references.

There is no generic `generated`, `gen`, `pb`, fixture, test, or production-path
exemption. In particular, `services/rts-engine/crates/sim/src/pb/mod.rs` is an
authored replay subset and is checked. A `@generated` comment does not exempt a
file. Generators themselves remain covered; generated source within their
string literals is data. Exclusion changes are reviewed policy changes.

## Narrow allowlist

Allowlisting applies only after parsing an actual comment node. The entire
comment must match, not merely contain a magic word:

- JS/TS/TSX single-line `// @ts-expect-error` and `// @ts-ignore`, optionally
  followed by a single-line reason; `// @ts-check` and `// @ts-nocheck` with no
  appended prose. These preserve compiler directives, not new permission to
  suppress type errors.
- TypeScript/TSX triple-slash `<reference ... />` with a single `path`, `types`,
  or `lib` quoted attribute (optionally `resolution-mode="import"` or
  `"require"`), or `no-default-lib="true"`. No trailing explanation is allowed.
- JS/TS/TSX single-line `// biome-ignore lint/a11y/useSemanticElements: reason`
  and `// biome-ignore lint/correctness/useExhaustiveDependencies: reason`.
  These are the repository's existing specific Biome directive forms. No
  blanket `biome-ignore-all`, category-wide suppression, ESLint directive, or
  other lint rule is allowed by default.
- JS/TS/TSX/Rust ordinary `// ...` or `/* ... */` containing only
  `SPDX-License-Identifier: ID`, where ID is `MIT`, `Apache-2.0`, `BSD-2-Clause`,
  `BSD-3-Clause`, `ISC`, or `MPL-2.0`; or only
  `Copyright (c) YYYY[-YYYY] Holder`. Rust doc comments are not license
  exemptions. Arbitrary `@license` text is not an exemption.

Preserve required notices and directives. If a genuinely required form or full
legal notice is not covered, request an explicit reviewed allowlist addition;
do not delete the notice or hide it in an excluded path. Allowlisting a
recognized directive does not validate its placement or authorize its use.

## Fixed legacy baseline

`scripts/comments/baseline.json` records 2,654 existing disallowed comment
occurrences in 235 filenames (2,636 distinct entries) inherited from
`main@dc6d34998cc1d78da417cf40825a79687cc9179d`. Initial anchors reflect the
introduced tooling/wiring snapshot; no new explanatory comments were added.
Each entry stores the filename, full parsed comment source, preceding and
following code anchors, and an explicit occurrence count. Entries are sorted
lexicographically by the JSON identity tuple; there are no timestamps or line
numbers in the identity.

An identity is `(repository-relative filename, exact comment text, before,
after)`. Text normalizes CRLF to LF and trims trailing whitespace. Each anchor
is up to three adjacent nonblank code lines before/after the comment, trimmed
at line edges. Anchors are computed from a temporary in-memory copy with only
parser-identified comment spans blanked (newlines preserved), so anchor text is
derived from syntax, not from stripping source with patterns. Byte offsets
preserve Unicode correctness. Nothing is written back to source.

Each baseline count can be consumed only that many times in its own identity.
Deleting a comment is fine; copying it adds an occurrence and fails. Different
files, changed text, and movement to different code contexts do not borrow
allowances. Blank-line shifts, unrelated changes away from anchors, and CRLF
conversion do not invalidate entries. Changing adjacent code can deliberately
invalidate an old entry: prefer removing the obsolete explanation or moving it
to docs, not expanding the baseline. As with any content-based baseline,
identical text in identical code contexts within one file is indistinguishable;
it shares a bounded count, never a global text-only allowance. A file rename
requires explicit baseline review if its legacy comments must remain.

Widening the rules to `html_comment`, then replacing text-shape JSX recovery
guards with structural ancestry and sibling guards, and finally replacing
`html_comment`-only detection with the marker-token/data-span classifier above,
was each reviewed against the pinned baseline. The authored tree contains no
legacy `html_comment` occurrence and no statement-position Annex B comment, so
none of those changes added or regenerated an entry. A future grammar or rule
change must be reviewed the same way before any baseline entry is added.

The baseline is immutable during check, tests, validation, and CI. There is no
update/autofix script or environment-variable bypass. Future additions,
re-anchoring, counts, and filename migrations require a separate, explicit
reviewed policy change that identifies the affected source occurrences,
justifies retention, and reviews the precise JSON diff. Routine feature work
must not regenerate it. Baseline reductions are reviewed too; unused entries
do not fail ordinary checking, so deletion never forces a baseline refresh.
