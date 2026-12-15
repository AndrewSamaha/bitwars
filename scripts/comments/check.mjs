import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { scan, violations } from "./policy.mjs";

const repository = fileURLToPath(new URL("../../", import.meta.url));

try {
  const args = process.argv.slice(2);
  if (args.length !== 0 && (args.length !== 2 || args[0] !== "--root")) {
    throw new Error("Usage: node scripts/comments/check.mjs [--root directory]");
  }
  const root = args.length ? resolve(args[1]) : repository;
  const baseline = JSON.parse(readFileSync(resolve(root, "scripts/comments/baseline.json"), "utf8"));
  const { files, comments } = scan(root);
  const failures = violations(comments, baseline);
  for (const { file, line, column, text } of failures) {
    console.error(`${file}:${line}:${column}: disallowed code comment: ${JSON.stringify(text)}`);
  }
  if (failures.length) {
    console.error(`${failures.length} new/unbaselined comment(s). Use clear code; put rationale in docs. See docs/tools/comments.md. Baseline updates require explicit policy review.`);
    process.exitCode = 1;
  } else {
    console.log(`Comment policy passed: ${files.length} authored JS/TS/TSX/Rust files; ${comments.length} legacy comment occurrences. Baseline unchanged.`);
  }
} catch (error) {
  console.error(`Comment check failed: ${error.message}`);
  process.exitCode = 1;
}
