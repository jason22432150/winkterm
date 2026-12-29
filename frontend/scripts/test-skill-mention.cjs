const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const ts = require("typescript");
require.extensions[".ts"] = (m, file) =>
  m._compile(
    ts.transpileModule(fs.readFileSync(file, "utf8"), {
      compilerOptions: {
        module: ts.ModuleKind.CommonJS,
        target: ts.ScriptTarget.ES2017,
      },
    }).outputText,
    file,
  );
const {
  findSkillMention,
  usableSkills,
  filterSkillsByNamePrefix,
  insertSkillMention,
} = require("../src/lib/skillMention.ts");

const SKILLS = [
  { name: "nginx-502", description: "Diagnose nginx 502.", enabled: true, valid: true },
  { name: "disk-full", description: "Check disk usage.", enabled: true, valid: true },
  { name: "disabled-one", description: "Hidden.", enabled: false, valid: true },
  { name: "broken", description: "Invalid.", enabled: true, valid: false },
];

test("opens at start of input", () => {
  assert.deepEqual(findSkillMention("@ng", 3), { start: 0, end: 3, query: "ng" });
});

test("opens after whitespace", () => {
  assert.deepEqual(findSkillMention("use @di", 7), { start: 4, end: 7, query: "di" });
});

test("opens after newline", () => {
  assert.deepEqual(findSkillMention("use\n@n", 6), { start: 4, end: 6, query: "n" });
});

test("ignores user@host", () => {
  assert.equal(findSkillMention("user@host", 9), null);
});

test("ignores fullwidth at-sign", () => {
  assert.equal(findSkillMention("＠ng", 3), null);
});

test("empty query after @ still opens", () => {
  assert.deepEqual(findSkillMention("@", 1), { start: 0, end: 1, query: "" });
});

test("usableSkills keeps enabled valid skills only", () => {
  assert.deepEqual(
    usableSkills(SKILLS).map((item) => item.name),
    ["nginx-502", "disk-full"],
  );
});

test("filters by case-insensitive name prefix", () => {
  assert.deepEqual(
    filterSkillsByNamePrefix(usableSkills(SKILLS), "NG").map((item) => item.name),
    ["nginx-502"],
  );
});

test("returns no match for unknown prefix", () => {
  assert.deepEqual(filterSkillsByNamePrefix(usableSkills(SKILLS), "zzz"), []);
});

test("inserts mention with trailing space", () => {
  const mention = findSkillMention("please @ng now", 10);
  assert.deepEqual(insertSkillMention("please @ng now", mention, "nginx-502"), {
    text: "please @nginx-502  now",
    caret: 18,
  });
});

test("keeps text after the caret when inserting", () => {
  const mention = findSkillMention("@幫我檢查設定", 1);
  assert.deepEqual(mention, { start: 0, end: 1, query: "" });
  assert.deepEqual(insertSkillMention("@幫我檢查設定", mention, "nginx-502"), {
    text: "@nginx-502 幫我檢查設定",
    caret: 11,
  });
});
