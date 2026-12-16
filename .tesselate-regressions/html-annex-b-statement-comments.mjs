#!/usr/bin/env node
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const checker = join(root, "scripts/comments/check.mjs");
const extensions = ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"];

function fixture(run) {
  const directory = mkdtempSync(join(tmpdir(), "tesselate-annex-b-statement-"));
  const write = (file, content) => {
    mkdirSync(dirname(join(directory, file)), { recursive: true });
    writeFileSync(join(directory, file), content);
  };
  write("scripts/comments/baseline.json", `${JSON.stringify({ version: 1, entries: [] }, null, 2)}\n`);
  const check = () => spawnSync(process.execPath, [checker, "--root", directory], {
    cwd: tmpdir(), encoding: "utf8",
  });
  try {
    assert.equal(spawnSync("git", ["init", "--quiet", directory]).status, 0);
    run({ directory, write, check });
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

fixture(({ write, check }) => {
  for (const extension of extensions) {
    write(`same.${extension}`,
      "export const before = 1;\n<!-- avoid </b> confusion in templates\nexport const value = 2;\n");
  }
  const result = check();
  assert.equal(result.status, 1, result.stderr);
  for (const extension of extensions) {
    assert.match(result.stderr,
      new RegExp(`same\\.${extension}:2:1: disallowed code comment: "<!-- avoid </b> confusion in templates"`),
      extension);
  }
  assert.match(result.stderr, /8 new\/unbaselined comment/);
});

fixture(({ write, check }) => {
  write("serialize.cjs", "export const before = 1;\n<!-- avoid </script> injection when serializing\nexport const value = 2;\n");
  write("template.js", "export const before = 1;\n<!-- notes on </template> handling\nexport const value = 2;\n");
  write("span.tsx", "export const before = 1;\n<!-- notes on </span> handling\nexport const value = 2;\n");
  write("closing.js", "export const before = 1;\nconst middle = 2;\n--> closing prose </span>\nexport const value = 3;\n");
  const result = check();
  assert.equal(result.status, 1, result.stderr);
  assert.match(result.stderr, /serialize\.cjs:2:1: disallowed code comment: "<!-- avoid <\/script> injection when serializing"/);
  assert.match(result.stderr, /template\.js:2:1: disallowed code comment: "<!-- notes on <\/template> handling"/);
  assert.match(result.stderr, /span\.tsx:2:1: disallowed code comment: "<!-- notes on <\/span> handling"/);
  assert.match(result.stderr, /closing\.js:3:1: disallowed code comment: "--> closing prose <\/span>"/);
});

fixture(({ write, check }) => {
  write("body.ts", "class C {\n  m() {}\n  <!-- class body comment\n}\n");
  write("body-fn.ts", "function f() {\n  <!-- function body comment\n  return 1;\n}\n");
  write("body-obj.ts", "const o = {\n  <!-- object literal comment\n  x: 1,\n};\n");
  write("body-broken.ts", "const value = ;\n<!-- real comment after a syntax error\nexport const other = 2;\n");
  const result = check();
  assert.equal(result.status, 1, result.stderr);
  assert.match(result.stderr, /body\.ts:3:3: disallowed code comment: "<!-- class body comment"/);
  assert.match(result.stderr, /body-fn\.ts:2:3: disallowed code comment: "<!-- function body comment"/);
  assert.match(result.stderr, /body-obj\.ts:2:3: disallowed code comment: "<!-- object literal comment"/);
  assert.match(result.stderr, /body-broken\.ts:2:1: disallowed code comment: "<!-- real comment after a syntax error"/);
});

fixture(({ directory, write, check }) => {
  write("view.tsx", [
    "export const View = () => (",
    "  <div",
    '    aria-label="--> arrow"',
    '    title="<!-- note -->"',
    "  >",
    '    {"<!-- child string -->"}',
    "  </div>",
    ");",
  ].join("\n") + "\n");
  write("single.tsx", 'export const single = <div title="<!-- attribute -->" />;\n');
  write("expression.tsx", 'export const expression = <span>{"<!-- expression -->"}</span>;\n');
  write("escaped.tsx", "export const escaped = <p>step 1 --&gt; 2 and &lt;!-- literal</p>;\n");
  write("attribute.jsx", 'export const attribute = <div title="<!-- attribute -->" />;\n');
  write("data.ts", [
    'const url = "https://example.test/<!-- path -->";',
    "const template = `--> template`;",
    "const regex = /<!--|-->/;",
    "const comparison = 4 < 5;",
  ].join("\n") + "\n");
  write("data.rs", 'fn main() { let raw = r###"/* raw /* nested */ // */"###; }\n');
  write("allowed.ts", [
    "// @ts-expect-error required negative type contract",
    "// @ts-ignore - upstream type mismatch",
    "// @ts-check",
    "// @ts-nocheck",
    "// biome-ignore lint/a11y/useSemanticElements: accessible SVG group",
    "// biome-ignore lint/correctness/useExhaustiveDependencies: selection change",
    '/// <reference types="node" />',
    "// SPDX-License-Identifier: MIT",
    "// Copyright (c) 2020-2026 Example Authors",
    "export const value = 1;",
  ].join("\n") + "\n");
  const baseline = readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8");
  const result = check();
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Baseline unchanged/);
  assert.equal(readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8"), baseline);
});

console.log("Annex B statement-comment detection regression passed.");
