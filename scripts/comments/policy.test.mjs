import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { allowed, artifactDirectories, baselineEntries, generatedPaths, scan, violations } from "./policy.mjs";

const checker = fileURLToPath(new URL("./check.mjs", import.meta.url));

function fixture(run) {
  const root = mkdtempSync(join(tmpdir(), "bitwars-comments-"));
  const write = (file, content) => {
    mkdirSync(dirname(join(root, file)), { recursive: true });
    writeFileSync(join(root, file), content);
  };
  const baseline = (comments = []) => write("scripts/comments/baseline.json",
    `${JSON.stringify({ version: 1, entries: baselineEntries(comments) }, null, 2)}\n`);
  const cli = () => spawnSync(process.execPath, [checker, "--root", root], { cwd: tmpdir(), encoding: "utf8" });
  try {
    baseline();
    run({ root, write, baseline, cli });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test("parser rules cover every extension, multiline, JSX, Rust nested and documentation comments", () => {
  fixture(({ root, write }) => {
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
      write(`source.${extension}`, "// ordinary\nconst value = 1; /* multi\nline */\n");
    }
    write("view.jsx", "const view = <div>{/* jsx */}<span title='// data'/></div>;\n");
    write("view.tsx", "const view = <div>{/* tsx */}</div>;\n");
    write("source.rs", "//! inner line docs\n/// outer line docs\n/*! inner block /* nested */ docs */\n/** outer block /* nested */ docs */\n/* ordinary /* nested */ end */\nfn main() {} // ordinary\n");
    const { files, comments } = scan(root);
    assert.equal(files.length, 11);
    assert.equal(comments.length, 24);
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
      assert.equal(comments.filter((entry) => entry.file === `source.${extension}`).length, 2, extension);
    }
    const rust = comments.filter((entry) => entry.file === "source.rs");
    assert.equal(rust.length, 6);
    assert.equal(rust[4].text, "/* ordinary /* nested */ end */");
    assert.equal(rust[5].line, 6);
    assert(comments.some((entry) => entry.text === "/* jsx */"));
    assert(comments.some((entry) => entry.text === "/* tsx */"));
  });
});

test("Annex B html_comment nodes are detected in every JavaScript, TypeScript, and TSX extension", () => {
  fixture(({ root, write, cli }) => {
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
      write(`html.${extension}`,
        `const before = 1;\n<!-- opening html-style comment in ${extension}\nexport const value = 2;\n--> closing html-style comment in ${extension}\n`);
    }
    const { comments } = scan(root);
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
      const found = comments.filter((entry) => entry.file === `html.${extension}`);
      assert.deepEqual(found.map((entry) => entry.text),
        [`<!-- opening html-style comment in ${extension}`, `--> closing html-style comment in ${extension}`], extension);
      assert.deepEqual(found.map((entry) => entry.line), [2, 4], extension);
    }
    const baseline = readFileSync(join(root, "scripts/comments/baseline.json"), "utf8");
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /html\.cjs:2:1: disallowed code comment: "<!-- opening html-style comment in cjs"/);
    assert.match(result.stderr, /html\.tsx:4:1: disallowed code comment: "--> closing html-style comment in tsx"/);
    assert.match(result.stderr, /16 new\/unbaselined comment/);
    assert.equal(readFileSync(join(root, "scripts/comments/baseline.json"), "utf8"), baseline);
  });
});

test("html_comment detection ignores strings, templates, regexes, URLs, and JSX text or attributes", () => {
  fixture(({ root, write, cli }) => {
    const javascript = String.raw`const url = "https://example.test/<!-- path -->";
const quoted = '--> not a comment';
const escaped = "\\u003c!-- escaped -->";
const regex = /<!--|-->/;
const template = \`
  <!-- template line -->
  --> template close
\`;
const comparison = 4 < 5;
` .replaceAll("\\`", "`");
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) write(`data.${extension}`, javascript);
    write("view.jsx", `export const View = () => (
  <ul title="<!-- attribute -->">
    <li>price 10 --> 20</li>
    <li>
      <!-- jsx text -->
      --> more jsx text
    </li>
  </ul>
);
`);
    write("view.tsx", `export const View = ({ ok }: { ok: boolean }) => (
  <>
    <p>step 1 --> 2</p>
    <p title="--> attribute">{"<!-- expression string -->"}</p>
    {ok ? <span>a --> b</span> : <span>{/<!--|-->/}</span>}
  </>
);
`);
    assert.deepEqual(scan(root).comments, []);
    const result = cli();
    assert.equal(result.status, 0, result.stderr);
  });
});

test("parser-recovery JSX text containing raw comment markers is residue, not a reported comment", () => {
  fixture(({ root, write, cli }) => {
    write("inline.jsx", [
      "const mid = <div>text <!-- mid --></div>;",
      "const nested = <div><!-- jsx text --></div>;",
      "const expression = <div>{\">\"} <!-- raw</div>;",
      "const tagged = <p>see <!-- here</p>;",
      "const fragment = <>{[1].map((item) => <b key={item}>{item}</b>)}</>;",
      "export const value = 1;",
    ].join("\n"));
    write("inline.tsx", [
      "const mid = <div>text <!-- mid --></div>;",
      "const nested = <div><!-- jsx text --></div>;",
      "const expression = <div>{\">\"} <!-- raw</div>;",
      "export const value = 2;",
    ].join("\n"));
    write("anchored.js", [
      "const before = 1;",
      "<!-- documented rationale",
      "const middle = 2;",
      "--> documented rationale end",
      "const after = 3;",
    ].join("\n"));
    write("clean.tsx", "const clean = <div>{/* intentional */}</div>;\nexport const value = 4;\n");
    const { comments } = scan(root);
    assert.deepEqual(comments.map((entry) => [entry.file, entry.text]), [
      ["anchored.js", "<!-- documented rationale"],
      ["anchored.js", "--> documented rationale end"],
      ["clean.tsx", "/* intentional */"],
    ]);
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /anchored\.js:2:1: disallowed code comment/);
    assert.match(result.stderr, /3 new\/unbaselined comment/);
  });
});

test("Annex B comments after marker-bearing JSX data are still reported", () => {
  fixture(({ root, write, cli }) => {
    const shapes = {
      attribute: ['export const View = () => <div title="<!-- attribute -->">{">"}</div>;'],
      "multiline-attribute": [
        "export const View = () => (",
        '  <div title="--> attribute">',
        "    {1}",
        "  </div>",
        ");",
      ],
      expression: ['export const View = () => <span>{"<!-- expression -->"}</span>;'],
      text: ["export const View = () => <p>price 10 --> 20</p>;"],
    };
    const expected = {};
    for (const [name, data] of Object.entries(shapes)) {
      for (const extension of ["jsx", "tsx"]) {
        const lines = [...data, "<!-- explain the eager view", "export const eager = 1;",
          "--> explain the lazy view", "export const lazy = 2;"];
        write(`shape-${name}.${extension}`, `${lines.join("\n")}\n`);
        expected[`shape-${name}.${extension}`] = [[data.length + 1, 1], [data.length + 3, 1]];
      }
    }
    const { comments } = scan(root);
    assert.equal(comments.length, 16);
    for (const [file, positions] of Object.entries(expected)) {
      assert.deepEqual(comments.filter((entry) => entry.file === file).map((entry) => [entry.line, entry.column]),
        positions, file);
    }
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /shape-attribute\.jsx:2:1: disallowed code comment: "<!-- explain the eager view"/);
    assert.match(result.stderr, /shape-multiline-attribute\.tsx:6:1: disallowed code comment: "<!-- explain the eager view"/);
    assert.match(result.stderr, /shape-expression\.tsx:4:1: disallowed code comment: "--> explain the lazy view"/);
    assert.match(result.stderr, /16 new\/unbaselined comment/);
  });
});

test("comment markers inside ordinary comments are reported once per comment node", () => {
  fixture(({ root, write, cli }) => {
    write("markers.ts", [
      "/* block",
      "  <!-- inside a block comment",
      "  --> inside a block comment",
      "*/",
      "const value = 1; // --> trailing marker in a line comment",
    ].join("\n"));
    const { comments } = scan(root);
    assert.deepEqual(comments.map((entry) => [entry.line, entry.column, entry.text.startsWith("/*")]),
      [[1, 1, true], [5, 18, false]]);
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /markers\.ts:1:1: disallowed code comment/);
    assert.match(result.stderr, /markers\.ts:5:18: disallowed code comment/);
  });
});

test("comment markers in strings, templates, regexes, URLs, raw strings, and JSX text stay data", () => {
  fixture(({ root, write, cli }) => {
    const javascript = [
      'const url = "https://example.test/?q=-->&x=<!--";',
      "const quoted = '--> quoted arrow';",
      "const template = `",
      "--> template arrow at line start",
      "<!-- template open at line start",
      "`;",
      "const regex = /-->|<!--/;",
      "const interpolated = `prefix ${'-->'} suffix`;",
      "export const value = 1;",
    ].join("\n");
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) write(`data.${extension}`, javascript);
    write("text.jsx", [
      "export const View = () => (",
      "  <pre>",
      "    price --&gt; 20",
      "    <code>--&gt; escaped</code>",
      "  </pre>",
      ");",
    ].join("\n"));
    write("text.tsx", [
      "export const View = ({ text }: { text: string }) => (",
      "  <div title=\"--> attribute\">{`--> template`}</div>",
      ");",
    ].join("\n"));
    write("raw.rs", [
      "fn main() {",
      '    let raw = r#"',
      "--> raw arrow at line start",
      "<!-- raw open at line start",
      '"#;',
      '    let quoted = "--> string";',
      "}",
    ].join("\n"));
    assert.deepEqual(scan(root).comments, []);
    const result = cli();
    assert.equal(result.status, 0, result.stderr);
  });
});

test("comment-like JSX text that cannot parse stays unreported residue", () => {
  fixture(({ root, write, cli }) => {
    for (const extension of ["jsx", "tsx"]) {
      write(`invalid.${extension}`, [
        "const mid = <div>text <!-- mid --></div>;",
        "const nested = <div><!-- jsx text --></div>;",
        'const expression = <div>{">"} <!-- raw</div>;',
        "export const value = 1;",
      ].join("\n"));
    }
    assert.deepEqual(scan(root).comments, []);
    assert.equal(cli().status, 0);
  });
});

test("markup-quoting Annex B prose is reported, including closing tags", () => {
  fixture(({ root, write, cli }) => {
    write("tagged.ts", "const before = 1;\n<!-- keeps </span> wrapper balanced -->\nconst after = 3;\n");
    write("tagged.js", "const before = 1;\n<!-- avoids </script> confusion\nconst after = 3;\n");
    write("tagged.cjs", "const before = 1;\n<!-- notes on </template> handling\nconst after = 3;\n");
    const { comments } = scan(root);
    assert.deepEqual(comments.map((entry) => entry.text).sort(), [
      "<!-- avoids </script> confusion",
      "<!-- keeps </span> wrapper balanced -->",
      "<!-- notes on </template> handling",
    ]);
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /tagged\.js:2:1: disallowed code comment: "<!-- avoids <\/script> confusion"/);
    assert.match(result.stderr, /tagged\.cjs:2:1: disallowed code comment: "<!-- notes on <\/template> handling"/);
  });
});

test("the same Annex B statement text yields the same verdict in every JavaScript extension", () => {
  fixture(({ root, write, cli }) => {
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
      write(`same.${extension}`,
        "export const before = 1;\n<!-- avoid </b> confusion in templates\nexport const value = 2;\n");
    }
    const { comments } = scan(root);
    assert.equal(comments.length, 8);
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
      const found = comments.filter((entry) => entry.file === `same.${extension}`);
      assert.deepEqual(found.map((entry) => [entry.line, entry.column]), [[2, 1]], extension);
    }
    const result = cli();
    assert.equal(result.status, 1);
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
      assert.match(result.stderr, new RegExp(`same\\.${extension}:2:1: disallowed code comment`), extension);
    }
  });
});

test("Annex B comments in function, class, and object bodies are reported", () => {
  fixture(({ root, write, cli }) => {
    write("body.ts", "class C {\n  m() {}\n  <!-- class body comment\n}\n");
    write("body-fn.ts", "function f() {\n  <!-- function body comment\n  return 1;\n}\n");
    write("body-obj.ts", "const o = {\n  <!-- object literal comment\n  x: 1,\n};\n");
    const { comments } = scan(root);
    assert.deepEqual(comments.map((entry) => [entry.file, entry.line, entry.column]), [
      ["body-fn.ts", 2, 3],
      ["body-obj.ts", 2, 3],
      ["body.ts", 3, 3],
    ]);
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /body\.ts:3:3: disallowed code comment/);
    assert.match(result.stderr, /body-fn\.ts:2:3: disallowed code comment/);
  });
});

test("valid JSX attribute and expression strings containing comment markers are data", () => {
  fixture(({ root, write, cli }) => {
    write("multiline.tsx", [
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
    write("valid.jsx", [
      'export const attribute = <div title="<!-- attribute -->" />;',
      'export const expression = <span>{"<!-- expression -->"}</span>;',
    ].join("\n") + "\n");
    assert.deepEqual(scan(root).comments, []);
    assert.equal(cli().status, 0);
  });
});

test("html_comment nodes keep the narrow directive and license allowlist and reject nearby prose", () => {
  fixture(({ root, write, cli }) => {
    write("allowed.ts", [
      "// @ts-expect-error required negative type contract",
      "/// <reference types=\"node\" />",
      "// SPDX-License-Identifier: MIT",
      "const value = 1;",
    ].join("\n"));
    write("mixed.tsx", [
      "const view = <div>{/* keep */}</div>;",
      "<!-- explanatory html comment",
      "const other = 2;",
      "--> more explanatory html comment",
    ].join("\n"));
    const { comments } = scan(root);
    assert.deepEqual(comments.map((entry) => entry.text),
      ["/* keep */", "<!-- explanatory html comment", "--> more explanatory html comment"]);
    const result = cli();
    assert.equal(result.status, 1);
    assert.doesNotMatch(result.stderr, /allowed\.ts/);
    assert.match(result.stderr, /mixed\.tsx:2:1: disallowed code comment/);
  });
});

test("strings, URLs, regex, templates, JSX text, and Rust raw strings are data", () => {
  fixture(({ root, write, cli }) => {
    const javascript = String.raw`const url = "https://example.test/*path*/";
const quoted = '// not a comment';
const escaped = "\\\" // still data";
const regex = /https?:\/\/[^/]+\/\*data\*\//;
const template = \`/* template */ // data\`;
` .replaceAll("\\`", "`");
    for (const ext of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) write(`data.${ext}`, javascript);
    write("data.rs", String.raw`fn main() {
let url = "https://example.test/*path*/";
let raw = r###"/* raw /* nested */ // */"###;
let bytes = br#"// bytes"#;
let slash = '/';
}`);
    write("view.tsx", 'const view = <div title="/* attribute */">https://example.test // text</div>;');
    assert.deepEqual(scan(root).comments, []);
    const result = cli();
    assert.equal(result.status, 0, result.stderr);
  });
});

test("comment-like data does not conceal comments in template interpolations or after Unicode", () => {
  fixture(({ root, write }) => {
    write("data.ts", 'const data = `// text ${1 /* interpolation */}`; const unicode = "\u00e9"; // real\n');
    const { comments } = scan(root);
    assert.deepEqual(comments.map((entry) => entry.text), ["/* interpolation */", "// real"]);
    assert(comments[1].before.includes('"\u00e9"'));
  });
});

test("language-specific directives and narrow legal notices pass through the real parser", () => {
  fixture(({ root, write, cli }) => {
    const directives = [
      "// @ts-expect-error required negative type contract",
      "// @ts-ignore - upstream type mismatch",
      "// @ts-check",
      "// @ts-nocheck",
      "// biome-ignore lint/a11y/useSemanticElements: accessible SVG group",
      "// biome-ignore lint/correctness/useExhaustiveDependencies: selection change",
    ].join("\n");
    for (const ext of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
      write(`allowed.${ext}`, `${directives}\nconst value = 1;\n`);
    }
    write("refs.d.ts", '/// <reference types="node" />\n/// <reference path="./types.d.ts" />\n/// <reference lib="esnext" />\n/// <reference no-default-lib="true"/>\n/// <reference types="node" resolution-mode="require" />\n');
    for (const ext of ["js", "ts", "tsx", "rs"]) {
      write(`license.${ext}`, "// SPDX-License-Identifier: MIT\n/* SPDX-License-Identifier: Apache-2.0 */\n// Copyright (c) 2020-2026 Example Authors\n");
    }
    assert.deepEqual(scan(root).comments, []);
    const result = cli();
    assert.equal(result.status, 0, result.stderr);
  });
});

test("magic words, blanket lint suppressions, malformed and wrong-language directives fail", () => {
  fixture(({ root, write, cli }) => {
    const invalid = [
      "// rationale about @ts-ignore", "// @ts-ignore-extra", "// @ts-nocheck explanation",
      "/* @ts-ignore */", "// biome-ignore lint: everything", "// biome-ignore-all lint: everything",
      "// biome-ignore lint/suspicious/noExplicitAny: not approved", "// eslint-disable",
      "// @generated skip me", "// @license explanatory prose", "/* SPDX-License-Identifier: MIT\nextra prose */",
      '/// <reference types="node" /> extra prose',
    ];
    write("invalid.ts", `${invalid.join("\n")}\nconst value = 1;\n`);
    write("invalid.rs", '// @ts-ignore\n/// SPDX-License-Identifier: MIT\n/** SPDX-License-Identifier: MIT */\nfn main() {}\n');
    write("invalid.js", '/// <reference types="node" />\n');
    assert.equal(scan(root).comments.length, invalid.length + 4);
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /invalid\.ts:1:1: disallowed code comment/);
    assert.match(result.stderr, /Baseline updates require explicit policy review/);
    assert.equal(allowed("// @ts-ignore", "Rust"), false);
  });
});

test("only explicit artifact paths are excluded; authored pb/gen and new hidden files stay covered", () => {
  fixture(({ root, write }) => {
    for (const directory of artifactDirectories) write(`nested/${directory}/ignored.ts`, "// excluded\n");
    for (const path of generatedPaths) write(path.endsWith("/") ? `${path}generated.rs` : path, "// generated\n");
    for (const path of ["new.ts", ".hidden/new.mts", "src/generated/new.js", "src/gen/new.ts", "src/pb/mod.rs",
      "services/rts-engine/crates/sim/src/pb/mod.rs", "packages/content/scripts/new.js", "other/next-env.d.ts"]) {
      write(path, "// authored\n");
    }
    write(".gitignore", "new.ts\n.hidden\n");
    write(".ignore", "src\n");
    const { files, comments } = scan(root);
    assert.equal(files.length, 8);
    assert.equal(comments.length, 8);
    assert(comments.some((entry) => entry.file === "new.ts"));
    assert(comments.some((entry) => entry.file === ".hidden/new.mts"));
  });
});

test("baseline counts occurrences, tolerates line shifts, and binds text to file and code context", () => {
  fixture(({ root, write, baseline, cli }) => {
    const source = "const start = 1;\n// legacy\n// legacy\nconst end = 2;\n";
    write("legacy.ts", source);
    const original = scan(root).comments;
    baseline(original);
    assert.equal(baselineEntries(original)[0].count, 2);
    const saved = readFileSync(join(root, "scripts/comments/baseline.json"), "utf8");
    write("legacy.ts", `\n\n${source}`);
    assert.equal(cli().status, 0);
    write("legacy.ts", source.replaceAll("\n", "\r\n"));
    assert.equal(cli().status, 0);
    write("legacy.ts", source.replace("// legacy\n", ""));
    assert.equal(cli().status, 0);
    write("legacy.ts", source.replace("const end", "// legacy\nconst end"));
    let result = cli();
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /1 new\/unbaselined comment/);
    write("legacy.ts", source);
    write("copy.ts", source);
    assert.equal(cli().status, 1);
    rmSync(join(root, "copy.ts"));
    write("moved.ts", source);
    rmSync(join(root, "legacy.ts"));
    assert.equal(cli().status, 1);
    rmSync(join(root, "moved.ts"));
    write("legacy.ts", "const unrelated = 3;\n// legacy\nconst other = 4;\n");
    assert.equal(cli().status, 1);
    write("legacy.ts", `${source.replaceAll("// legacy\n", "")}const moved = 3;\n// legacy\nconst destination = 4;\n`);
    assert.equal(cli().status, 1);
    write("legacy.ts", source.replaceAll("// legacy", "// changed"));
    assert.equal(cli().status, 1);
    assert.equal(readFileSync(join(root, "scripts/comments/baseline.json"), "utf8"), saved);
    assert.equal(violations(original, { version: 1, entries: [] }).length, 2);
    assert.deepEqual(baselineEntries([...original].reverse()), baselineEntries(original));
  });
});

test("CLI checks genuinely untracked files and never mutates source or baseline", () => {
  fixture(({ root, write, cli }) => {
    const source = "// new authored file\nexport const value = 1;\n";
    assert.equal(spawnSync("git", ["init", "--quiet", root]).status, 0);
    write("new.cts", source);
    const untracked = spawnSync("git", ["ls-files", "--others"], { cwd: root, encoding: "utf8" });
    assert.match(untracked.stdout, /new\.cts/);
    const baseline = readFileSync(join(root, "scripts/comments/baseline.json"), "utf8");
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /new\.cts:1:1: disallowed code comment/);
    assert.equal(readFileSync(join(root, "new.cts"), "utf8"), source);
    assert.equal(readFileSync(join(root, "scripts/comments/baseline.json"), "utf8"), baseline);
    assert.equal(cli().status, 1);
  });
});

test("missing or malformed baseline fails closed", () => {
  fixture(({ root, write, cli }) => {
    write("scripts/comments/baseline.json", "{not json}");
    assert.equal(cli().status, 1);
    write("scripts/comments/baseline.json", JSON.stringify({ version: 1, entries: [{ count: -1 }] }));
    assert.equal(cli().status, 1);
    rmSync(join(root, "scripts/comments/baseline.json"));
    assert.equal(cli().status, 1);
  });
});

test("unrelated code shifts outside anchors do not invalidate legacy occurrences", () => {
  fixture(({ root, write, baseline, cli }) => {
    const source = "const a = 1;\nconst b = 2;\nconst c = 3;\nconst d = 4;\n// legacy\nconst e = 5;\n";
    write("shift.ts", source);
    baseline(scan(root).comments);
    write("shift.ts", `import value from "module";\n${source}`);
    assert.equal(cli().status, 0);
  });
});

test("a masked-parser data span never grandfathers a parsed comment in the same file", () => {
  fixture(({ root, write, baseline, cli }) => {
    const padding = ["const first = 1;", "const second = 2;", "const third = 3;"];
    const variants = [
      ["stray-backtick", "js", "<!-- legacy note with ` stray backtick", "const tail = `closing template`;"],
      ["unpaired-backtick", "jsx", "<!-- legacy note with ` unpaired tick", "const tail = `paired template`;"],
      ["apostrophe", "ts", "<!-- legacy note doesn't parse cleanly", "const tail = 'single quoted';"],
      ["double-quote", "tsx", '<!-- legacy note with "unpaired double quote', "const tail = `template`;"],
    ];
    baseline(variants.map(([name, extension, legacy]) => ({
      file: `legacy-${name}.${extension}`, text: legacy, before: "const before = 1;",
      after: padding.join("\n"), count: 1,
    })));
    const saved = readFileSync(join(root, "scripts/comments/baseline.json"), "utf8");
    for (const [name, extension, legacy, tail] of variants) {
      write(`legacy-${name}.${extension}`, ["const before = 1;", legacy, ...padding,
        "<!-- brand new explanatory comment", tail].join("\n") + "\n");
    }
    const result = cli();
    assert.equal(result.status, 1);
    for (const [name, extension] of variants) {
      assert.match(result.stderr,
        new RegExp(`legacy-${name}\\.${extension}:6:1: disallowed code comment: "<!-- brand new explanatory comment"`),
        result.stderr);
    }
    assert.match(result.stderr, /4 new\/unbaselined comment/);
    assert.equal(readFileSync(join(root, "scripts/comments/baseline.json"), "utf8"), saved);
  });
});

test("newly authored marker comments are reported even after a template literal later in the file", () => {
  fixture(({ root, write, cli }) => {
    write("fresh.js", ["const before = 1;", "<!-- first fresh comment", "const middle = 2;",
      "<!-- second fresh comment", "const tail = `template`;"].join("\n") + "\n");
    write("fresh.ts", ["const before = 1;", "<!-- first fresh comment", "const middle = 2;",
      "<!-- second fresh comment", "const tail = 'quoted';"].join("\n") + "\n");
    const { comments } = scan(root);
    assert.deepEqual(comments.map((entry) => [entry.file, entry.line]), [
      ["fresh.js", 2], ["fresh.js", 4], ["fresh.ts", 2], ["fresh.ts", 4],
    ]);
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /fresh\.js:2:1: disallowed code comment: "<!-- first fresh comment"/);
    assert.match(result.stderr, /fresh\.ts:4:1: disallowed code comment: "<!-- second fresh comment"/);
    assert.match(result.stderr, /4 new\/unbaselined comment/);
  });
});

test("multiline marker-bearing JSX data stays silent while a following Annex B comment fails", () => {
  fixture(({ root, write, cli }) => {
    write("view.jsx", [
      'export const View = () => <div title="<!-- attribute -->">',
      '  {"body"}',
      "</div>;",
    ].join("\n") + "\n");
    write("data.tsx", [
      'const url = "https://example.test/<!-- path -->";',
      "const template = `",
      "  --> template close",
      "`;",
      "export const value = 1;",
    ].join("\n") + "\n");
    assert.deepEqual(scan(root).comments, []);
    assert.equal(cli().status, 0);
    write("followed.jsx", [
      'export const View = () => <div title="<!-- attribute -->">',
      '  {"body"}',
      "</div>;",
      "<!-- explain the eager view",
      "export const eager = 1;",
    ].join("\n") + "\n");
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /followed\.jsx:4:1: disallowed code comment: "<!-- explain the eager view"/);
    assert.match(result.stderr, /1 new\/unbaselined comment/);
  });
});

test("mid-line closing markers are reported where the parser emits a comment node", () => {
  fixture(({ root, write, cli }) => {
    write("statement.js", "const value = 1; --> reported after a statement\nexport const tail = 2;\n");
    write("call.ts", "consume(); --> reported after a called statement\nexport const tail = 2;\n");
    const { comments } = scan(root);
    assert.deepEqual(comments.map((entry) => [entry.file, entry.line, entry.column, entry.text]), [
      ["call.ts", 1, 12, "--> reported after a called statement"],
      ["statement.js", 1, 18, "--> reported after a statement"],
    ]);
    const result = cli();
    assert.equal(result.status, 1);
    assert.match(result.stderr, /statement\.js:1:18: disallowed code comment: "--> reported after a statement"/);
    assert.match(result.stderr, /call\.ts:1:12: disallowed code comment: "--> reported after a called statement"/);
    assert.match(result.stderr, /2 new\/unbaselined comment/);
  });
});

test("mid-line closing markers the parser drops stay silent in every JavaScript extension", () => {
  fixture(({ root, write, cli }) => {
    for (const extension of ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"]) {
      write(`silent.${extension}`, [
        "if (ready) { consume(); } --> dropped after a block",
        "if (ready) { consume(); }--> dropped after a tight block",
        "function helper() {} --> dropped after a declaration",
        "run() --> dropped after a call without a semicolon",
        "export const tail = 1;",
      ].join("\n"));
    }
    assert.deepEqual(scan(root).comments, []);
    assert.equal(cli().status, 0);
  });
});
