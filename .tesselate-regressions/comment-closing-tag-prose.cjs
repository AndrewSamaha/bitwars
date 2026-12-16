#!/usr/bin/env node
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } = require("node:fs");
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
  const directory = mkdtempSync(join(tmpdir(), "tesselate-closing-prose-"));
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
    run({ write, check });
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
      new RegExp(`same\\.${extension}:2:1: disallowed code comment: "<!-- avoid </b> confusion in templates"`), extension);
  }
  assert.match(result.stderr, /8 new\/unbaselined comment/);
});

fixture(({ write, check }) => {
  write("serialize.cjs", "export const before = 1;\n<!-- avoid </script> injection when serializing\nexport const value = 2;\n");
  write("template.js", "export const before = 1;\n<!-- notes on </template> handling\nexport const value = 2;\n");
  write("span.tsx", "export const before = 1;\n<!-- notes on </span> handling\nexport const value = 2;\n");
  write("balanced.js", "const a = 1;\n<!-- keeps </div> balanced -->\nconst b = 2;\n");
  const result = check();
  assert.equal(result.status, 1, result.stderr);
  assert.match(result.stderr, /serialize\.cjs:2:1: disallowed code comment: "<!-- avoid <\/script> injection when serializing"/);
  assert.match(result.stderr, /template\.js:2:1: disallowed code comment: "<!-- notes on <\/template> handling"/);
  assert.match(result.stderr, /span\.tsx:2:1: disallowed code comment: "<!-- notes on <\/span> handling"/);
  assert.match(result.stderr, /balanced\.js:2:1: disallowed code comment: "<!-- keeps <\/div> balanced -->"/);
  assert.match(result.stderr, /4 new\/unbaselined comment/);
});

fixture(({ write, check }) => {
  for (const extension of extensions) {
    write(`data.${extension}`, [
      'const url = "https://example.test/<!-- path -->";',
      "const template = `",
      "  --> template close",
      "  <!-- template open",
      "`;",
      "const regex = /<!--|-->/;",
      "export const value = 1;",
    ].join("\n"));
  }
  write("valid.tsx", [
    "export const View = ({ ok }: { ok: boolean }) => (",
    "  <div",
    '    aria-label="--> arrow"',
    '    title="<!-- note -->"',
    "  >",
    '    {"<!-- child string -->"}',
    "    {ok ? <span>a --&gt; b</span> : null}",
    "  </div>",
    ");",
  ].join("\n"));
  write("data.rs", 'fn main() { let raw = r###"/* raw /* nested */ // */"###; }\n');
  const result = check();
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Baseline unchanged/);
});

fixture(({ write, check }) => {
  write("allowed.ts", [
    "// @ts-expect-error required negative type contract",
    "// @ts-ignore - upstream type mismatch",
    "// @ts-check",
    "// @ts-nocheck",
    "// biome-ignore lint/a11y/useSemanticElements: accessible SVG group",
    '/// <reference types="node" />',
    '/// <reference path="./types.d.ts" />',
    "// SPDX-License-Identifier: MIT",
    "// Copyright (c) 2020-2026 Example Authors",
    "export const allowed = 1;",
  ].join("\n"));
  write("prose.ts", "// rationale about @ts-ignore\n// @ts-ignore-extra\n// eslint-disable\nconst value = 1;\n");
  const result = check();
  assert.equal(result.status, 1);
  assert.doesNotMatch(result.stderr, /allowed\.ts/);
  assert.match(result.stderr, /prose\.ts:1:1: disallowed code comment/);
});

console.log("Closing-tag prose comment regression passed.");
