import assert from "node:assert/strict";
import test from "node:test";
import {readFileSync} from "node:fs";
import {setAccessKey,getAccessKey,clearAccessKey,browserSessionMarker,bearerSession} from "../src/lib/auth.ts";
test("browser identity is memory-only and legacy storage is discarded",()=>{
  const values=new Map([["winkterm-access-key","legacy-key"]]);
  const localStorage={removeItem:k=>values.delete(k),setItem:()=>assert.fail("Credential persisted")};
  globalThis.window={};globalThis.localStorage=localStorage;
  try{
    const marker="winkterm-session-id-"+"a".repeat(32);
    const bearer="winkterm-session-token-"+"b".repeat(64);
    assert.ok(browserSessionMarker(marker));assert.ok(bearerSession(bearer));assert.ok(!browserSessionMarker(bearer));
    setAccessKey(marker);assert.equal(getAccessKey(),marker);assert.ok(!values.has("winkterm-access-key"));
    setAccessKey(bearer);assert.equal(getAccessKey(),bearer);clearAccessKey();assert.equal(getAccessKey(),"");
  }finally{delete globalThis.window;delete globalThis.localStorage;}
});
test("Rust authentication uses the server exchange, no raw legacy browser key or persistent storage",()=>{
  const gate=readFileSync(new URL("../src/components/AuthGate/index.tsx",import.meta.url),"utf8");
  assert.match(gate,/X-Winkterm-Session/);
  assert.doesNotMatch(gate,/setAccessKey\(trimmed\)/);
  assert.match(gate,/setPhase\("legacy"\)/);
  const stored=readFileSync(new URL("../src/lib/auth.ts",import.meta.url),"utf8");
  assert.doesNotMatch(stored,/(?:localStorage|sessionStorage)\.setItem\(/);
});
