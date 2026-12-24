import test from "node:test";
import assert from "node:assert/strict";
import { buildSshAuth, inlineSshAuth, assertSafeTransport, parseSshPort } from "../src/components/RustSSHPanel/credentialAuth.ts";

const target = { host: "Lab.Example", port: 22, trust: "trusted" };
const saved = { id: "test-id", host: "lab.example", port: 22, username: "alice" };
const password = { authType: "password", password: "disposable", privateKey: "unused-key", passphrase: "unused-passphrase" };
const pem = { ...password, authType: "key" };

test("saved authentication emits only credential_id, never inline fields", () => {
  for (const fields of [password, pem]) {
    assert.deepEqual(buildSshAuth(target, "alice", saved.id, saved, fields), { credential_id: saved.id });
  }
});
test("unknown, missing, mismatched and deleted references cannot fall back", () => {
  for (const item of [undefined, {...saved, id: "other"}, {...saved, host: "elsewhere"}, {...saved, port: 2222}, {...saved, username: "bob"}]) {
    assert.equal(buildSshAuth(target, "alice", saved.id, item, password), null);
  }
});
test("host-key trust and nonempty SSH username are required for both modes", () => {
  for (const host of [null, {...target, trust: "unknown"}, {...target, trust: "changed"}]) {
    assert.equal(buildSshAuth(host, "alice", saved.id, saved, password), null);
    assert.equal(buildSshAuth(host, "alice", "", undefined, password), null);
  }
  assert.equal(buildSshAuth(target, " ", saved.id, saved, password), null);
});
test("inline mode retains compatible mutually exclusive password and key payloads", () => {
  assert.deepEqual(buildSshAuth(target, "alice", "", undefined, password), {auth_type: "password", password: "disposable"});
  assert.deepEqual(inlineSshAuth(pem), {auth_type: "key", private_key: "unused-key", passphrase: "unused-passphrase"});
  assert.deepEqual(inlineSshAuth({...pem, passphrase: ""}), {auth_type: "key", private_key: "unused-key"});
  assert.equal(inlineSshAuth({...password, password: ""}), null);
  assert.equal(inlineSshAuth({...pem, privateKey: ""}), null);
});
test("transport permits matching HTTPS and explicitly local HTTP only", () => {
  assert.doesNotThrow(() => assertSafeTransport("https://app.example/", "https://api.example", "https://api.example"));
  assert.doesNotThrow(() => assertSafeTransport("http://localhost:3000/", "http://127.0.0.1:8000", "http://127.0.0.1:8000"));
  assert.doesNotThrow(() => assertSafeTransport("https://app.example/path", "", ""));
  assert.throws(() => assertSafeTransport("https://app.example/", "https://api.example", "http://api.example"));
  assert.throws(() => assertSafeTransport("https://app.example/", "https://api.example", "https://different.example"));
  assert.throws(() => assertSafeTransport("https://app.example/", "http://api.example", "http://api.example"));
  assert.throws(() => assertSafeTransport("http://app.example/", "https://api.example", "https://api.example"));
  assert.throws(() => assertSafeTransport("https://app.example/", "ftp://localhost", "ftp://localhost"));
  assert.throws(() => assertSafeTransport("https://app.example/", "https://user:pass@api.example", "https://user:pass@api.example"));
});

test("SSH port editing and request validation never coerce empty or invalid input", () => {
  for (const [input, expected] of [["1", 1], ["22", 22], ["23222", 23222], ["65535", 65535]]) {
    assert.equal(parseSshPort(input), expected);
  }
  for (const input of ["", " ", "0", "-1", "65536", "1.5", "2e2", "0x16", "Infinity", "22 ", "abc"]) {
    assert.equal(parseSshPort(input), null);
  }
});

import { normalizeBackendUrl } from "../src/lib/backend.ts";
import { readFileSync } from "node:fs";

test("native backend selection accepts origins and rejects credentials or ambiguous paths", () => {
  assert.equal(normalizeBackendUrl(" https://api.example:8443/ "), "https://api.example:8443");
  assert.equal(normalizeBackendUrl("http://127.0.0.1:8000"), "http://127.0.0.1:8000");
  assert.equal(normalizeBackendUrl("https://[::1]:8443/"), "https://[::1]:8443");
  for (const value of ["", "ftp://localhost", "https://alice:secret@api.example",
    "https://api.example?key=secret", "https://api.example/#", "https://api.example/path",
    "https://api.example\\other"]) {
    assert.throws(() => normalizeBackendUrl(value), value);
  }
});

test("backend selection clears the old credential before saving and reloading", () => {
  const gate = readFileSync(new URL("../src/components/AuthGate/index.tsx", import.meta.url), "utf8");
  const handler = gate.slice(gate.indexOf("const handleSaveServer"), gate.indexOf("const handleSubmit"));
  assert.match(handler, /normalizeBackendUrl\(server, isRustAndroid\(\)\);[\s\S]*clearAccessKey\(\);\s*setBackendUrl\(next\);[\s\S]*window\.location\.reload\(\)/);
});

test("terminal diagnostics do not log input, output, raw socket URLs or close reasons", () => {
  const source = readFileSync(new URL("../src/lib/websocket.ts", import.meta.url), "utf8");
  // Lightweight source guard to supplement the existing browser E2E.
  assert.doesNotMatch(source, /data=\$\{|truncate\(|reason=\$\{|redactUrl\(/);
  assert.doesNotMatch(source, /log\.(?:info|debug|warn|error)\([^\n]*\b(?:wsUrl|event\.data|event\.reason)\b/);
});
