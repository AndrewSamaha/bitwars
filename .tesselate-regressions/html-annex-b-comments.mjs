#!/usr/bin/env node
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const checker = join(root, "scripts/comments/check.mjs");

function installed() {
  if (process.env.COMMENTS_REGRESSION_SKIP_INSTALL === "1") {
    assert.ok(existsSync(join(root, "node_modules/@ast-grep/cli/ast-grep")));
    return;
  }
  const result = spawnSync("pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"], {
    cwd: root, stdio: "inherit",
  });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, "frozen dependency installation must succeed");
}

function fixture(run) {
  const directory = mkdtempSync(join(tmpdir(), "tesselate-annex-b-"));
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

installed();

fixture(({ directory, write, check }) => {
  for (const extension of ["js", "cjs", "ts", "tsx"]) {
    write(`untracked-${extension}.${extension}`,
      `export const before = 1;\n<!-- opening annex b comment in ${extension}\nexport const middle = 2;\n--> closing annex b comment in ${extension}\n`);
  }
  const untracked = spawnSync("git", ["ls-files", "--others"], { cwd: directory, encoding: "utf8" });
  assert.equal(untracked.status, 0);
  assert.match(untracked.stdout, /untracked-cjs\.cjs/);
  const baseline = readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8");
  const failure = check();
  assert.notEqual(failure.status, 0, "an empty baseline must reject new annex b comments");
  for (const extension of ["js", "cjs", "ts", "tsx"]) {
    assert.match(failure.stderr, new RegExp(`untracked-${extension}\\.${extension}:2:1: disallowed code comment: "<!-- opening annex b comment in ${extension}"`));
    assert.match(failure.stderr, new RegExp(`untracked-${extension}\\.${extension}:4:1: disallowed code comment: "--> closing annex b comment in ${extension}"`));
  }
  assert.equal(readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8"), baseline);
  for (const extension of ["js", "cjs", "ts", "tsx"]) {
    assert.equal(readFileSync(join(directory, `untracked-${extension}.${extension}`), "utf8"),
      `export const before = 1;\n<!-- opening annex b comment in ${extension}\nexport const middle = 2;\n--> closing annex b comment in ${extension}\n`);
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
  for (const extension of ["js", "cjs", "ts", "tsx"]) write(`data.${extension}`, data);
  write("view.tsx", [
    'export const View = () => <div title="<!-- attribute -->">',
    "  <p>price 10 --> 20</p>",
    "  <p>{'<!-- expression string -->'}</p>",
    "</div>;",
  ].join("\n"));
  write("allowed.ts", [
    "// @ts-expect-error required negative type contract",
    '/// <reference types="node" />',
    "// SPDX-License-Identifier: MIT",
    "export const allowed = 1;",
  ].join("\n"));
  const passed = check();
  assert.equal(passed.status, 0, passed.stderr);
  assert.match(passed.stdout, /Baseline unchanged/);
});

fixture(({ write, check }) => {
  write("mixed.tsx", [
    "const view = <div>{/* intentional */}</div>;",
    "<!-- explanatory annex b comment",
    "export const other = 2;",
    "--> trailing annex b comment",
  ].join("\n"));
  const failure = check();
  assert.notEqual(failure.status, 0);
  assert.match(failure.stderr, /mixed\.tsx:2:1: disallowed code comment: "<!-- explanatory annex b comment"/);
  assert.match(failure.stderr, /mixed\.tsx:4:1: disallowed code comment: "--> trailing annex b comment"/);
});

console.log("Annex B html_comment detection regression passed.");
