#!/usr/bin/env node
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { dirname, join, resolve } = require("node:path");

const root = resolve(__dirname, "..");
const checker = join(root, "scripts/comments/check.mjs");

if (process.env.COMMENTS_REGRESSION_SKIP_INSTALL !== "1") {
  const install = spawnSync("pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"], {
    cwd: root, stdio: "inherit",
  });
  assert.equal(install.status, 0, "frozen dependency installation must succeed");
} else {
  assert.ok(existsSync(join(root, "node_modules/@ast-grep/cli/ast-grep")));
}

const padding = ["const first = 1;", "const second = 2;", "const third = 3;"];

const variants = [
  ["stray-backtick", "js", "<!-- legacy note with ` stray backtick", "const tail = `closing template`;"],
  ["unpaired-backtick", "jsx", "<!-- legacy note with ` unpaired tick", "const tail = `paired template`;"],
  ["apostrophe", "ts", "<!-- legacy note doesn't parse cleanly", "const tail = 'single quoted';"],
  ["double-quote", "tsx", '<!-- legacy note with "unpaired double quote', "const tail = `template`;"],
];

function fixture(run) {
  const directory = mkdtempSync(join(tmpdir(), "tesselate-masked-bypass-"));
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
  const entries = [];
  const extended = [];
  for (const [name, extension, legacy, tail] of variants) {
    const file = `legacy-${name}.${extension}`;
    entries.push({ file, text: legacy, before: "const before = 1;", after: padding.join("\n"), count: 1 });
    extended.push([file, ["const before = 1;", legacy, ...padding,
      "<!-- brand new explanatory comment", tail].join("\n") + "\n"]);
  }
  write("scripts/comments/baseline.json", JSON.stringify({ version: 1, entries }, null, 2) + "\n");
  const baselineText = readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8");
  for (const [file, source] of extended) write(file, source);
  const untracked = spawnSync("git", ["ls-files", "--others"], { cwd: directory, encoding: "utf8" });
  assert.match(untracked.stdout, /legacy-stray-backtick\.js/);

  const result = check();
  assert.equal(result.status, 1,
    `a new comment after a legacy marker comment must not be grandfathered: ${result.stdout}${result.stderr}`);
  for (const [name, extension] of variants) {
    assert.match(result.stderr,
      new RegExp(`legacy-${name}\\.${extension}:6:1: disallowed code comment: "<!-- brand new explanatory comment"`),
      result.stderr);
  }
  assert.match(result.stderr, /4 new\/unbaselined comment/);
  assert.equal(readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8"), baselineText);
  for (const [file, source] of extended) assert.equal(readFileSync(join(directory, file), "utf8"), source);
});

fixture(({ write, check }) => {
  write("fresh.js", ["const before = 1;", "<!-- first fresh comment", "const middle = 2;",
    "<!-- second fresh comment", "const tail = `template`;"].join("\n") + "\n");
  write("fresh.ts", ["const before = 1;", "<!-- first fresh comment", "const middle = 2;",
    "<!-- second fresh comment", "const tail = 'quoted';"].join("\n") + "\n");
  const result = check();
  assert.equal(result.status, 1, result.stderr);
  assert.match(result.stderr, /fresh\.js:2:1: disallowed code comment: "<!-- first fresh comment"/);
  assert.match(result.stderr, /fresh\.js:4:1: disallowed code comment: "<!-- second fresh comment"/);
  assert.match(result.stderr, /fresh\.ts:2:1: disallowed code comment: "<!-- first fresh comment"/);
  assert.match(result.stderr, /fresh\.ts:4:1: disallowed code comment: "<!-- second fresh comment"/);
  assert.match(result.stderr, /4 new\/unbaselined comment/);
});

fixture(({ write, check }) => {
  write("view.jsx", [
    'export const A = () => <div title="<!-- attribute -->">',
    '  {"body"}',
    "</div>;",
  ].join("\n") + "\n");
  write("residue.jsx", [
    "const mid = <div>text <!-- mid --></div>;",
    "const nested = <div><!-- jsx text --></div>;",
    "export const value = 1;",
  ].join("\n") + "\n");
  write("data.tsx", [
    'const url = "https://example.test/<!-- path -->";',
    "const template = `",
    "  --> template close",
    "`;",
    "const regex = /<!--|-->/;",
    "export const value = 2;",
  ].join("\n") + "\n");
  write("allowed.ts", [
    "// @ts-expect-error required negative type contract",
    "// @ts-check",
    '/// <reference types="node" />',
    "// SPDX-License-Identifier: MIT",
    "export const allowed = 1;",
  ].join("\n") + "\n");
  const result = check();
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Baseline unchanged/);
});

console.log("Masked-string baseline bypass regression passed.");
