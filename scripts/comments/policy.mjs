import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const cli = require.resolve("@ast-grep/cli/ast-grep");
const config = fileURLToPath(new URL("./sgconfig.yml", import.meta.url));
const rule = fileURLToPath(new URL("./rules.yml", import.meta.url));
const dataRule = fileURLToPath(new URL("./data.yml", import.meta.url));
export const extensions = new Set([".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts", ".rs"]);
export const artifactDirectories = new Set([
  ".git", "node_modules", ".yarn", ".pnpm-store", "target", ".next", ".turbo",
  "dist", ".dist", "build", "out", "coverage", "storybook-static", ".vercel",
]);
export const generatedPaths = [
  "packages/shared/src/gen/",
  "services/rts-engine/src/pb/",
  "packages/content/preload-entity-types.ts",
  "apps/web/next-env.d.ts",
];

export function excluded(path) {
  return path.split("/").some((part) => artifactDirectories.has(part)) ||
    generatedPaths.some((entry) => entry.endsWith("/") ? `${path}/`.startsWith(entry) : path === entry);
}

export function sourceFiles(root) {
  const files = [];
  function visit(directory) {
    for (const entry of readdirSync(resolve(root, directory), { withFileTypes: true })) {
      const path = directory ? `${directory}/${entry.name}` : entry.name;
      if (excluded(path)) continue;
      if (entry.isSymbolicLink()) throw new Error(`Unsupported symlink outside artifact exclusions: ${path}`);
      if (entry.isDirectory()) visit(path);
      else if (entry.isFile() && extensions.has(extname(path))) files.push(path);
    }
  }
  visit("");
  return files.sort();
}

export function allowed(text, language) {
  const comment = text.replace(/\r\n/g, "\n").trimEnd();
  const js = ["JavaScript", "TypeScript", "Tsx"].includes(language);
  if (js && /^\/\/[ \t]*@ts-(?:expect-error|ignore)(?:[ \t]+[^\n]+)?$/.test(comment)) return true;
  if (js && /^\/\/[ \t]*@ts-(?:check|nocheck)[ \t]*$/.test(comment)) return true;
  if (js && /^\/\/[ \t]*biome-ignore lint\/(?:a11y\/useSemanticElements|correctness\/useExhaustiveDependencies): [^\n]+$/.test(comment)) return true;
  if (["TypeScript", "Tsx"].includes(language) && /^\/\/\/\s*<reference (?:types|path|lib)=(?:"[^"\n]+"|'[^'\n]+')(?: resolution-mode="(?:import|require)")?\s*\/>$/.test(comment)) return true;
  if (["TypeScript", "Tsx"].includes(language) && /^\/\/\/\s*<reference no-default-lib="true"\s*\/>$/.test(comment)) return true;
  const notice = comment.startsWith("//") && !comment.startsWith("///") && !comment.startsWith("//!")
    ? comment.slice(2).trim()
    : comment.startsWith("/*") && !comment.startsWith("/**") && !comment.startsWith("/*!") && comment.endsWith("*/")
      ? comment.slice(2, -2).trim() : "";
  return /^SPDX-License-Identifier: (?:MIT|Apache-2\.0|BSD-2-Clause|BSD-3-Clause|ISC|MPL-2\.0)$/.test(notice) ||
    /^Copyright \(c\) \d{4}(?:-\d{4})? [^\n/*]+$/.test(notice);
}

function scanMatches(files, ruleFile, root) {
  const matches = [];
  for (let i = 0; i < files.length; i += 80) {
    const result = spawnSync(process.execPath, [cli, "scan", "--config", config, "--rule", ruleFile,
      "--json=compact", "--no-ignore", "hidden", "--no-ignore", "dot", "--no-ignore", "vcs",
      "--no-ignore", "global", "--no-ignore", "exclude", "--", ...files.slice(i, i + 80)],
    { cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
    if (result.error) throw result.error;
    if (result.status !== 0) throw new Error(`ast-grep failed (${result.status}): ${result.stderr}`);
    matches.push(...JSON.parse(result.stdout));
  }
  return matches;
}

const markerTokens = [["<!--", 4], ["-->", 3]];
const htmlCommentRule = /-html-comments$/;

function blank(bytes, start, end) {
  for (let i = start; i < end; i++) {
    if (bytes[i] !== 10 && bytes[i] !== 13) bytes[i] = 32;
  }
}

function lineStart(bytes, offset) {
  const previous = bytes.lastIndexOf(10, offset - 1);
  return previous < 0 ? 0 : previous + 1;
}

function lineEnd(bytes, offset) {
  let end = bytes.indexOf(10, offset);
  if (end < 0) end = bytes.length;
  while (end > offset && (bytes[end - 1] === 13 || bytes[end - 1] === 9 || bytes[end - 1] === 32)) end--;
  return end;
}

function lineColumn(bytes, offset) {
  let line = 1;
  let column = 1;
  for (let i = 0; i < offset; i++) {
    if (bytes[i] === 10) {
      line++;
      column = 1;
    } else {
      column++;
    }
  }
  return { line, column };
}

function startsLine(bytes, offset) {
  for (let i = lineStart(bytes, offset); i < offset; i++) {
    if (bytes[i] !== 32 && bytes[i] !== 9) return false;
  }
  return true;
}

function tokensIn(bytes, everyClose) {
  const found = [];
  for (const [token, length] of markerTokens) {
    const needle = Buffer.from(token, "latin1");
    for (let at = bytes.indexOf(needle); at >= 0; at = bytes.indexOf(needle, at + length)) {
      if (token === "-->" && !everyClose && !startsLine(bytes, at)) continue;
      found.push({ offset: at, length });
    }
  }
  return found.sort((a, b) => a.offset - b.offset);
}

function context(bytes, start, end) {
  const lines = (from, to) => bytes.subarray(from, to).toString()
    .split("\n").map((line) => line.trim()).filter(Boolean);
  return {
    before: lines(0, start).slice(-3).join("\n"),
    after: lines(end, bytes.length).slice(0, 3).join("\n"),
  };
}

const dataKinds = [["-jsx-data", "jsx"], ["-string-data", "string"]];

function dataKind(ruleId) {
  const entry = dataKinds.find(([suffix]) => ruleId.endsWith(suffix));
  if (!entry) throw new Error(`Unclassified comment-data rule: ${ruleId}`);
  return entry[1];
}

function spansByFile(root, files, ruleFile) {
  const spans = new Map(files.map((file) => [file, []]));
  if (files.length === 0) return spans;
  for (const node of scanMatches(files, ruleFile, root)) {
    spans.get(node.file).push({ ...node.range.byteOffset, kind: dataKind(node.ruleId) });
  }
  return spans;
}

function maskedFiles(root, files) {
  const scratch = mkdtempSync(join(tmpdir(), "bitwars-comments-recovery-"));
  const masked = [];
  for (const [index, file] of files.entries()) {
    const bytes = readFileSync(resolve(root, file));
    const copy = Buffer.from(bytes);
    for (const { offset, length } of tokensIn(bytes, true)) blank(copy, offset, offset + length);
    const maskedFile = join(scratch, `${index}${extname(file)}`);
    writeFileSync(maskedFile, copy);
    masked.push({ file, maskedFile });
  }
  return {
    masked,
    dispose: () => rmSync(scratch, { recursive: true, force: true }),
  };
}

function covered(offset, spans) {
  return spans.some((span) => span.start <= offset && offset < span.end);
}

function markerIn(span, found) {
  return found.find(({ offset }) => span.start <= offset && offset < span.end);
}

export function scan(root) {
  const files = sourceFiles(root);
  const matches = scanMatches(files, rule, root);
  const htmlFiles = files.filter((file) => extname(file) !== ".rs");
  const sources = new Map();
  const source = (file) => {
    if (!sources.has(file)) sources.set(file, readFileSync(resolve(root, file)));
    return sources.get(file);
  };
  const markers = new Map();
  const marked = [];
  for (const file of htmlFiles) {
    const bytes = source(file);
    markers.set(file, tokensIn(bytes, false));
    if (tokensIn(bytes, true).length) marked.push(file);
  }
  const stringData = new Map(marked.map((file) => [file, []]));
  const jsxResidue = new Map(marked.map((file) => [file, []]));
  if (marked.length) {
    for (const node of scanMatches(marked, dataRule, root)) {
      if (dataKind(node.ruleId) === "string") stringData.get(node.file).push(node.range.byteOffset);
    }
    const scratch = maskedFiles(root, marked);
    try {
      const byMasked = new Map(scratch.masked.map(({ file, maskedFile }) => [maskedFile, file]));
      for (const node of scanMatches(scratch.masked.map(({ maskedFile }) => maskedFile), dataRule, root)) {
        if (dataKind(node.ruleId) !== "jsx") continue;
        jsxResidue.get(byMasked.get(node.file)).push(node.range.byteOffset);
      }
    } finally {
      scratch.dispose();
    }
  }
  const known = new Map(marked.map((file) => [file, []]));
  for (const match of matches) {
    if (!known.has(match.file)) known.set(match.file, []);
    const span = { file: match.file, start: match.range.byteOffset.start, end: match.range.byteOffset.end,
      text: match.text, language: match.language, line: match.range.start.line + 1, column: match.range.start.column + 1 };
    if (htmlCommentRule.test(match.ruleId)) {
      const marker = markerIn(span, tokensIn(source(match.file), true));
      if (!marker) {
        known.get(match.file).push(span);
        continue;
      }
      if (covered(marker.offset, jsxResidue.get(match.file) ?? [])) continue;
      const bytes = source(match.file);
      known.get(match.file).push({ ...span, start: marker.offset,
        end: Math.min(span.end, lineEnd(bytes, marker.offset)),
        text: bytes.subarray(marker.offset, Math.min(span.end, lineEnd(bytes, marker.offset))).toString(),
        line: lineColumn(bytes, marker.offset).line, column: lineColumn(bytes, marker.offset).column });
      continue;
    }
    known.get(match.file).push(span);
  }
  for (const [file, found] of markers) {
    const bytes = source(file);
    for (const { offset } of found) {
      if (known.get(file).some((span) => span.start <= offset && offset < span.end)) continue;
      if (covered(offset, stringData.get(file) ?? []) || covered(offset, jsxResidue.get(file) ?? [])) continue;
      const end = lineEnd(bytes, offset);
      const { line, column } = lineColumn(bytes, offset);
      known.get(file).push({ file, start: offset, end, text: bytes.subarray(offset, end).toString(), line, column });
    }
  }
  const comments = [];
  for (const [file, spans] of [...known].sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)) {
    if (spans.length === 0) continue;
    const code = Buffer.from(source(file));
    for (const span of spans) blank(code, span.start, span.end);
    for (const span of spans.sort((a, b) => a.start - b.start)) {
      if (allowed(span.text, span.language)) continue;
      comments.push({ file, ...context(code, span.start, span.end),
        text: span.text.replace(/\r\n/g, "\n").trimEnd(), line: span.line, column: span.column });
    }
  }
  return { files, comments };
}

export function identity({ file, text, before, after }) {
  return JSON.stringify([file, text, before, after]);
}

export function baselineEntries(comments) {
  const entries = new Map();
  for (const { file, text, before, after } of comments) {
    const entry = { file, text, before, after, count: 0 };
    const key = identity(entry);
    if (!entries.has(key)) entries.set(key, entry);
    entries.get(key).count++;
  }
  return [...entries.values()].sort((a, b) => identity(a) < identity(b) ? -1 : identity(a) > identity(b) ? 1 : 0);
}

export function violations(comments, baseline) {
  if (baseline.version !== 1 || !Array.isArray(baseline.entries)) throw new Error("Invalid comment baseline format");
  const remaining = new Map();
  for (const entry of baseline.entries) {
    if (![entry.file, entry.text, entry.before, entry.after].every((value) => typeof value === "string") ||
      !Number.isSafeInteger(entry.count) || entry.count < 1 || remaining.has(identity(entry))) {
      throw new Error("Invalid or duplicate comment baseline entry");
    }
    remaining.set(identity(entry), entry.count);
  }
  return comments.filter((comment) => {
    const key = identity(comment);
    const count = remaining.get(key) ?? 0;
    if (count === 0) return true;
    remaining.set(key, count - 1);
    return false;
  });
}
