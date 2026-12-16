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
  const directory = mkdtempSync(join(tmpdir(), "tesselate-midline-closing-"));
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
    write(`reported.${extension}`,
      `export const before = 1;\nconst value = 2; --> reported mid-line note in ${extension}\nexport const after = 3;\n`);
  }
  const untracked = spawnSync("git", ["ls-files", "--others"], { cwd: directory, encoding: "utf8" });
  assert.match(untracked.stdout, /reported\.cjs/);
  assert.match(untracked.stdout, /reported\.tsx/);
  const baseline = readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8");
  const result = check();
  assert.equal(result.status, 1, result.stderr);
  for (const extension of extensions) {
    assert.match(result.stderr,
      new RegExp(`reported\\.${extension}:2:18: disallowed code comment: "--> reported mid-line note in ${extension}"`),
      extension);
  }
  assert.match(result.stderr, /8 new\/unbaselined comment/);
  assert.equal(readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8"), baseline);
  for (const extension of extensions) {
    assert.match(readFileSync(join(directory, `reported.${extension}`), "utf8"), /--> reported mid-line note/);
  }
});

fixture(({ write, check }) => {
  for (const extension of extensions) {
    write(`silent.${extension}`, [
      `if (ready) { consume(); } --> silent mid-line note in ${extension}`,
      `if (ready) { consume(); }--> silent tight note in ${extension}`,
      `function helper() {} --> silent declaration note in ${extension}`,
      `run() --> silent call note in ${extension}`,
      `export const after = 1;`,
    ].join("\n"));
  }
  const result = check();
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Baseline unchanged/);
  assert.doesNotMatch(result.stderr, /disallowed code comment/);
});

fixture(({ write, check }) => {
  write("mixed.ts", [
    "const value = 1; --> reported after a statement",
    "if (ready) { consume(); } --> silent after a block",
    "if (ready) { consume(); }--> silent after a tight block",
    "export const tail = 2;",
  ].join("\n"));
  const result = check();
  assert.equal(result.status, 1, result.stderr);
  assert.match(result.stderr, /mixed\.ts:1:18: disallowed code comment: "--> reported after a statement"/);
  assert.doesNotMatch(result.stderr, /mixed\.ts:2:/);
  assert.doesNotMatch(result.stderr, /mixed\.ts:3:/);
  assert.match(result.stderr, /1 new\/unbaselined comment/);
});

const policy = readFileSync(join(root, "docs/tools/comments.md"), "utf8");
assert.doesNotMatch(policy, /follows other code on the same line is treated as/,
  "policy must not claim that same-line closing markers are always ordinary text");
assert.match(policy, /`html_comment` node, which is reported wherever it occurs/,
  "policy must state that parser-produced closing markers are reported wherever they occur");
assert.match(policy, /counts only when it begins a line apart from/,
  "policy must state the line-start bound for dropped closing markers");

console.log("Mid-line closing-marker bound regression passed.");
