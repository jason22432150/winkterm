import test from "node:test";
import assert from "node:assert/strict";
import { terminalSocketUrl, terminalSocketBase, terminalLink, legacyChatSocketUrl, legacyVncSocketUrl } from "../src/lib/terminalTransport.ts";
const rust={engine:"rust",origin:"https://host.example"};
const python={...rust,engine:"python"};
const base="wss://host.example/ws/terminal";
const ticket="22222222-2222-4222-8222-222222222222";
test("Rust local and SSH terminal use scoped ticket only",()=>{
  assert.deepEqual(Object.fromEntries(new URL(terminalSocketUrl(rust,base,"tab-1","local",undefined,"secret",ticket)).searchParams),{ticket});
  assert.deepEqual(Object.fromEntries(new URL(terminalSocketUrl(rust,base,"ssh-1","ssh","connection","secret",ticket)).searchParams),{type:"ssh",connection_id:"connection",ticket});
  for(const invalid of [undefined,null,"","secret","11111111-1111-1111-1111-111111111111"])
    assert.throws(()=>terminalSocketUrl(rust,base,"tab-1","local",undefined,"secret",invalid));
  assert.throws(()=>terminalSocketUrl(rust,base,"../bad","local",undefined,"secret",ticket));
  assert.throws(()=>terminalSocketUrl(rust,base,"tab-1","ssh",undefined,"secret",ticket));
});
test("explicit Python preserves legacy key, unknown does not fall back",()=>{
  assert.deepEqual(Object.fromEntries(new URL(terminalSocketUrl(python,base,"tab-1","local",undefined,"secret")).searchParams),{key:"secret"});
  assert.equal(new URL(terminalSocketUrl(python,base,"tab-1","local",undefined,"")).search,"");
  assert.throws(()=>terminalSocketUrl(python,base,"tab-1","local",undefined,"secret",ticket));
  assert.throws(()=>terminalSocketUrl({...rust,engine:"unknown"},base,"tab-1","local",undefined,"secret"));
});
test("websocket origin, protocol and path must match before credentials",()=>{
  for(const invalid of ["wss://other.example/ws/terminal","ws://host.example/ws/terminal","wss://host.example/ws/chat","wss://u:p@host.example/ws/terminal","wss://host.example/ws/terminal?key=x","wss://host.example/ws/terminal#x"])
    assert.throws(()=>terminalSocketBase(rust.origin,invalid));
  assert.doesNotThrow(()=>terminalSocketBase("http://127.0.0.1:8001","ws://127.0.0.1:8001/ws/terminal"));
});
test("Rust terminal links only open ordinary HTTP(S) URLs",()=>{
  assert.equal(terminalLink("https://example.com/docs"),"https://example.com/docs");
  for(const invalid of ["javascript:alert(1)","file:///tmp/a","data:text/html,x","https://user:secret@example.com"])
    assert.throws(()=>terminalLink(invalid));
});

test("legacy chat and VNC require explicit Python and matching websocket origin",()=>{
  assert.equal(legacyChatSocketUrl(python,base,"fixture"),"wss://host.example/ws/chat?key=fixture");
  assert.throws(()=>legacyChatSocketUrl(rust,base,"fixture"));
  assert.throws(()=>legacyChatSocketUrl(python,"wss://wrong.example/ws/terminal","fixture"));
  assert.throws(()=>legacyChatSocketUrl(python,base+"?key=x","fixture"));
  const vnc="wss://host.example/ws/vnc";
  const url=new URL(legacyVncSocketUrl(python,vnc,"tab-1","id",5901,"fixture"));
  assert.equal(url.pathname,"/ws/vnc/tab-1");
  assert.deepEqual(Object.fromEntries(url.searchParams),{connection_id:"id",port:"5901",key:"fixture"});
  assert.throws(()=>legacyVncSocketUrl(rust,vnc,"tab-1","id",5901,"fixture"));
  assert.throws(()=>legacyVncSocketUrl(python,"wss://wrong.example/ws/vnc","tab-1","id",5901,"fixture"));
  assert.throws(()=>legacyVncSocketUrl(python,vnc,"../bad","id",5901,"fixture"));
});
