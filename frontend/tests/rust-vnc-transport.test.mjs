import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseVncPort, vncScope, vncEndpoints, vncSocketUrl } from "../src/components/VNCViewer/rustTransport.ts";
const id = "11111111-1111-4111-8111-111111111111";
const ticket = "22222222-2222-4222-8222-222222222222";
test("VNC conventional ports and saved UUID are mandatory", () => {
  assert.equal(parseVncPort("5900"), 5900);
  assert.equal(parseVncPort("5999"), 5999);
  for (const v of ["", "22", "5899", "6000", "5900.0", " 5900", "5e3"]) assert.equal(parseVncPort(v), null);
  assert.throws(() => vncScope("../bad", id, 5900));
  assert.throws(() => vncScope("vnc-1", "inline-secret", 5900));
  assert.throws(() => vncScope("vnc-1", id, 22));
  assert.deepEqual(vncScope("vnc-1", id, 5900), {session_id:"vnc-1", credential_id:id, port:5900});
});
test("Rust VNC uses matching secure API/WS origins only", () => {
  assert.deepEqual(vncEndpoints("https://app.example/", "https://api.example", "wss://api.example/ws/vnc"),
    {ticketUrl:"https://api.example/api/auth/vnc-ticket", socketBase:"wss://api.example/ws/vnc"});
  assert.doesNotThrow(() => vncEndpoints("http://localhost:3000/", "http://127.0.0.1:8000", "ws://127.0.0.1:8000/ws/vnc"));
  for (const [page, api, ws] of [
    ["https://app.example/", "https://api.example", "wss://elsewhere.example/ws/vnc"],
    ["https://app.example/", "https://api.example", "ws://api.example/ws/vnc"],
    ["http://app.example/", "https://api.example", "wss://api.example/ws/vnc"],
    ["https://app.example/", "http://127.0.0.1", "ws://127.0.0.1/ws/vnc"],
    ["https://app.example/", "https://api.example", "wss://api.example/ws/vnc?key=secret"],
    ["https://app.example/", "https://user:pass@api.example", "wss://api.example/ws/vnc"],
  ]) assert.throws(() => vncEndpoints(page, api, ws));
});
test("socket query has only the one-use capability and exact scope", () => {
  const url = new URL(vncSocketUrl("wss://api.example/ws/vnc", vncScope("vnc-1", id, 5901), ticket));
  assert.equal(url.pathname, "/ws/vnc/vnc-1");
  assert.deepEqual(Object.fromEntries(url.searchParams), {ticket, credential_id:id, port:"5901"});
  assert.throws(() => vncSocketUrl("wss://api.example/ws/vnc", vncScope("vnc-1", id, 5901), "access-key"));
});
test("Rust VNC viewer has no legacy credential fallback or persistence", () => {
  const viewer = readFileSync(new URL("../src/components/VNCViewer/RustVNCViewer.tsx", import.meta.url), "utf8");
  assert.doesNotMatch(viewer, /localStorage|sessionStorage|console\.|params\.set\("key"/);
  assert.match(viewer, /redirect: "error"/);
  assert.match(viewer, /generation\.current === gen/);
  const panes = readFileSync(new URL("../src/hooks/usePanes.ts", import.meta.url), "utf8");
  assert.match(panes, /JSON\.stringify\(withoutRustVncTabs\(state\)\)/);
});
