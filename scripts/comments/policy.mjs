import { readdirSync, readFileSync } from "node:fs";
import { extname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const cli = require.resolve("@ast-grep/cli/ast-grep");
const config = fileURLToPath(new URL("./sgconfig.yml", import.meta.url));
const rule = fileURLToPath(new URL("./rules.yml", import.meta.url));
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

export function scan(root) {
  const files = sourceFiles(root);
  const matches = [];
  for (let i = 0; i < files.length; i += 80) {
    const result = spawnSync(process.execPath, [cli, "scan", "--config", config, "--rule", rule,
      "--json=compact", "--no-ignore", "hidden", "--no-ignore", "dot", "--no-ignore", "vcs",
      "--no-ignore", "global", "--no-ignore", "exclude", "--", ...files.slice(i, i + 80)],
    { cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
    if (result.error) throw result.error;
    if (result.status !== 0) throw new Error(`ast-grep failed (${result.status}): ${result.stderr}`);
    matches.push(...JSON.parse(result.stdout));
  }
  matches.sort((a, b) => a.file < b.file ? -1 : a.file > b.file ? 1 : a.range.byteOffset.start - b.range.byteOffset.start);
  const byFile = new Map();
  for (const match of matches) {
    if (!byFile.has(match.file)) byFile.set(match.file, []);
    byFile.get(match.file).push(match);
  }
  const comments = [];
  for (const [file, nodes] of byFile) {
    const source = readFileSync(resolve(root, file));
    const code = Buffer.from(source);
    for (const node of nodes) {
      for (let i = node.range.byteOffset.start; i < node.range.byteOffset.end; i++) {
        if (code[i] !== 10 && code[i] !== 13) code[i] = 32;
      }
    }
    for (const node of nodes) {
      if (allowed(node.text, node.language)) continue;
      const { start, end } = node.range.byteOffset;
      const before = code.subarray(0, start).toString().split("\n").map((line) => line.trim()).filter(Boolean).slice(-3).join("\n");
      const after = code.subarray(end).toString().split("\n").map((line) => line.trim()).filter(Boolean).slice(0, 3).join("\n");
      comments.push({ file, text: node.text.replace(/\r\n/g, "\n").trimEnd(), before, after,
        line: node.range.start.line + 1, column: node.range.start.column + 1 });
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
