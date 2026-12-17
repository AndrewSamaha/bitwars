import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { scan } from "./policy.mjs";

const repository = fileURLToPath(new URL("../../", import.meta.url));

function isDirective(text) {
  const body = text.replace(/^\s*\/\/[/!]?\s*/, "").replace(/^\/\*+/, "").trimStart();
  return /^(#\[|@ts-|@jsx|@flow|eslint-|biome-|istanbul|webpack|sourceMappingURL|__PURE__|SPDX-|Copyright|@generated|@license|@preserve)/.test(body);
}

function stripFile(file, spans) {
  const original = readFileSync(resolve(repository, file));
  const lines = [];
  let cursor = 0;
  for (let index = 0; index <= original.length; index++) {
    if (index === original.length || original[index] === 10) {
      lines.push(original.subarray(cursor, index));
      cursor = index + 1;
    }
  }
  const ranges = spans.map(span => ({ start: span.start, end: span.end }));
  const out = [];
  let offset = 0;
  for (const line of lines) {
    const lineStart = offset;
    const lineEnd = offset + line.length;
    offset = lineEnd + 1;
    const covering = ranges.filter(range => range.start < lineEnd && range.end > lineStart);
    if (covering.length === 0) { out.push(line); continue; }
    const isWholeLine = covering.some(range => range.start <= lineStart + line.length - line.length + countIndent(line) && range.end >= lineEnd);
    const before = line.subarray(0, covering[0].start - lineStart).toString();
    const after = line.subarray(Math.min(covering[covering.length - 1].end - lineStart, line.length)).toString();
    const codeBefore = before.replace(/^[ \t]+/, "");
    const codeAfter = after.replace(/^[ \t]+/, "");
    if (isWholeLine || (!codeBefore.trim() && !codeAfter.trim())) continue;
    const rest = [codeBefore, codeAfter].filter(Boolean).join(" ").trimEnd();
    if (rest) out.push(Buffer.from(before.slice(0, before.length - codeBefore.length) + rest));
  }
  const text = out.map(line => line.toString().replace(/[ \t]+$/, "")).join("\n") + "\n";
  writeFileSync(resolve(repository, file), text.replace(/\n{3,}/g, "\n\n"));
  return spans.length;
}

function countIndent(line) {
  return line.toString().match(/^[ \t]*/)?.[0].length ?? 0;
}

try {
  const args = process.argv.slice(2);
  const apply = args.includes("--apply");
  if (args.filter(arg => arg !== "--apply").length) throw new Error("Usage: node scripts/comments/strip.mjs [--apply]");
  const { comments } = scan(repository);
  const byFile = new Map();
  let kept = 0;
  for (const comment of comments) {
    if (isDirective(comment.text)) { kept++; continue; }
    if (!byFile.has(comment.file)) byFile.set(comment.file, []);
    byFile.get(comment.file).push(comment);
  }
  let removed = 0;
  for (const [file, spans] of byFile) removed += apply ? stripFile(file, spans) : spans.length;
  console.log(`${apply ? "Removed" : "Would remove"} ${removed} comment(s) in ${byFile.size} file(s); kept ${kept} directive/license comment(s).`);
  if (apply) {
    writeFileSync(resolve(repository, "scripts/comments/baseline.json"), `${JSON.stringify({ version: 1, entries: [] }, null, 2)}\n`);
    execFileSync("git", ["-C", repository, "diff", "--stat"], { stdio: "inherit" });
  }
} catch (error) {
  console.error(`Comment strip failed: ${error.message}`);
  process.exitCode = 1;
}
