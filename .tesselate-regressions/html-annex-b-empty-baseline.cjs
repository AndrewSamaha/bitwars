#!/usr/bin/env node
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { dirname, join, resolve } = require("node:path");

const root = resolve(__dirname, "..");
const checker = join(root, "scripts/comments/check.mjs");
const extensions = ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"];

if (process.env.COMMENTS_REGRESSION_SKIP_INSTALL !== "1") {
  const install = spawnSync("pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"], {
    cwd: root, stdio: "inherit",
  });
  assert.equal(install.status, 0, "frozen dependency installation must succeed");
} else {
  assert.ok(existsSync(join(root, "node_modules/@ast-grep/cli/ast-grep")));
}

function fixture(run) {
  const directory = mkdtempSync(join(tmpdir(), "tesselate-html-empty-"));
  const write = (file, content) => {
    mkdirSync(dirname(join(directory, file)), { recursive: true });
    writeFileSync(join(directory, file), content);
  };
  write("scripts/comments/baseline.json", JSON.stringify({ version: 1, entries: [] }, null, 2) + "\n");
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

fixture(({ directory, write, check }) => {
  for (const extension of extensions) {
    write(`opening.${extension}`,
      `export const before = 1;\n<!-- opening html-style comment in ${extension}\nexport const after = 2;\n`);
    write(`closing.${extension}`,
      `export const before = 1;\nconst middle = 2;\n--> closing html-style comment in ${extension}\nexport const after = 3;\n`);
  }
  const untracked = spawnSync("git", ["ls-files", "--others"], { cwd: directory, encoding: "utf8" });
  assert.match(untracked.stdout, /opening\.cjs/);
  assert.match(untracked.stdout, /closing\.tsx/);
  const baseline = readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8");
  const result = check();
  assert.equal(result.status, 1, "an empty baseline must reject new html-style comments");
  for (const extension of extensions) {
    assert.match(result.stderr,
      new RegExp(`opening\\.${extension}:2:1: disallowed code comment: "<!-- opening html-style comment in ${extension}"`));
    assert.match(result.stderr,
      new RegExp(`closing\\.${extension}:3:1: disallowed code comment: "--> closing html-style comment in ${extension}"`));
  }
  assert.match(result.stderr, /16 new\/unbaselined comment/);
  assert.equal(readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8"), baseline);
  for (const extension of extensions) {
    assert.match(readFileSync(join(directory, `opening.${extension}`), "utf8"), /<!-- opening html-style comment/);
  }
});

fixture(({ write, check }) => {
  const data = [
    'const url = "https://example.test/<!-- path -->";',
    "const quoted = '--> not a comment';",
    "const regex = /<!--|-->/;",
    "const template = `",
    "  <!-- template line -->",
    "  --> template close",
    "`;",
    "export const value = 1;",
  ].join("\n");
  for (const extension of extensions) write(`data.${extension}`, data);
  write("view.jsx", [
    'export const View = () => <div title="<!-- attribute -->">',
    "  <p>price 10 --> 20</p>",
    "  <p>{'<!-- expression string -->'}</p>",
    "</div>;",
  ].join("\n"));
  write("view.tsx", [
    "export const View = ({ ok }: { ok: boolean }) => (",
    "  <>",
    '    <p title="--> attribute">{"<!-- expression -->"}</p>',
    "    {ok ? <span>a --> b</span> : <span>{/<!--|-->/}</span>}",
    "  </>",
    ");",
  ].join("\n"));
  write("raw.rs", 'fn main() { let raw = r###"/* raw /* nested */ // */"###; }\n');
  write("allowed.ts", [
    "// @ts-expect-error required negative type contract",
    "// @ts-ignore - upstream type mismatch",
    "// @ts-check",
    "// biome-ignore lint/a11y/useSemanticElements: accessible SVG group",
    '/// <reference types="node" />',
    "// SPDX-License-Identifier: MIT",
    "// Copyright (c) 2020-2026 Example Authors",
    "export const allowed = 1;",
  ].join("\n"));
  const result = check();
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Baseline unchanged/);
});

fixture(({ write, check }) => {
  write("mixed.tsx", [
    "const view = <div>{/* intentional */}</div>;",
    "<!-- explanatory html-style comment",
    "export const other = 2;",
    "--> trailing html-style comment",
  ].join("\n"));
  write("prose.js", "const before = 1;\n<!-- avoids </script> confusion\nconst after = 2;\n");
  const result = check();
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /mixed\.tsx:2:1: disallowed code comment: "<!-- explanatory html-style comment"/);
  assert.match(result.stderr, /mixed\.tsx:4:1: disallowed code comment: "--> trailing html-style comment"/);
  assert.match(result.stderr, /prose\.js:2:1: disallowed code comment: "<!-- avoids <\/script> confusion"/);
  assert.match(result.stderr, /4 new\/unbaselined comment/);
});

console.log("Annex B empty-baseline detection regression passed.");
