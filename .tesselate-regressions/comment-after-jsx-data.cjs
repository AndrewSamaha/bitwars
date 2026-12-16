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

function fixture(run) {
  const directory = mkdtempSync(join(tmpdir(), "tesselate-jsx-data-comments-"));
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

const shapes = {
  "single-attribute": ['export const View = () => <div title="<!-- attribute -->">{">"}</div>;'],
  "closing-attribute": ['export const View = () => <div title="--> attribute" />;'],
  "multiline-attribute": [
    "export const View = () => (",
    '  <div title="<!-- attribute -->">',
    '    {"body"}',
    "  </div>",
    ");",
  ],
  "multiline-closing": [
    "export const View = () => (",
    '  <div title="--> attribute">',
    '    {"body"}',
    "  </div>",
    ");",
  ],
  "expression": ['export const View = () => <span>{"<!-- expression -->"}</span>;'],
  "closing-expression": ['export const View = () => <span>{"--> expression"}</span>;'],
  "text": ["export const View = () => <p>price 10 --> 20</p>;"],
};

fixture(({ directory, write, check }) => {
  const expected = [];
  for (const [name, data] of Object.entries(shapes)) {
    for (const extension of ["jsx", "tsx"]) {
      const file = `${name}.${extension}`;
      const opening = data.length + 1;
      const closing = data.length + 3;
      write(file, [...data, "<!-- explain the eager view", "export const eager = 1;",
        "--> explain the lazy view", "export const lazy = 2;"].join("\n") + "\n");
      expected.push([file, opening, closing]);
    }
  }
  const untracked = spawnSync("git", ["ls-files", "--others"], { cwd: directory, encoding: "utf8" });
  assert.match(untracked.stdout, /multiline-attribute\.jsx/);
  const baseline = readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8");
  const result = check();
  assert.notEqual(result.status, 0, "comments after marker-bearing JSX data must be reported");
  for (const [file, opening, closing] of expected) {
    const name = file.replace(".", "\\.");
    assert.match(result.stderr,
      new RegExp(`${name}:${opening}:1: disallowed code comment: "<!-- explain the eager view"`), file);
    assert.match(result.stderr,
      new RegExp(`${name}:${closing}:1: disallowed code comment: "--> explain the lazy view"`), file);
  }
  assert.match(result.stderr, /28 new\/unbaselined comment/);
  assert.equal(readFileSync(join(directory, "scripts/comments/baseline.json"), "utf8"), baseline);
});

fixture(({ write, check }) => {
  for (const [name, data] of Object.entries(shapes)) {
    write(`data-only-${name}.jsx`, data.join("\n") + "\n");
    write(`data-only-${name}.tsx`, data.join("\n") + "\n");
  }
  write("invalid.jsx", [
    "const mid = <div>text <!-- mid --></div>;",
    "const nested = <div><!-- jsx text --></div>;",
    'const expression = <div>{">"} <!-- raw</div>;',
    "export const value = 1;",
  ].join("\n"));
  write("inline.tsx", [
    "const mid = <div>text <!-- mid --></div>;",
    "const nested = <div><!-- jsx text --></div>;",
    "export const value = 2;",
  ].join("\n"));
  const result = check();
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Baseline unchanged/);
});

fixture(({ write, check }) => {
  for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
    write(`same.${extension}`,
      "export const before = 1;\n<!-- avoid </b> confusion in templates\nexport const value = 2;\n");
  }
  write("standalone.js", "const before = 1;\n<!-- standalone comment\nconst after = 2;\nconst mid = 3;\n--> standalone close\nconst end = 4;\n");
  const result = check();
  assert.equal(result.status, 1, result.stderr);
  for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
    assert.match(result.stderr,
      new RegExp(`same\\.${extension}:2:1: disallowed code comment`), extension);
  }
  assert.match(result.stderr, /standalone\.js:2:1: disallowed code comment: "<!-- standalone comment"/);
  assert.match(result.stderr, /standalone\.js:5:1: disallowed code comment: "--> standalone close"/);
  assert.match(result.stderr, /10 new\/unbaselined comment/);
});

console.log("Comments following marker-bearing JSX data regression passed.");
