import test from "node:test";
import assert from "node:assert/strict";
import {plan, clip, register, bind, frame, watch} from "../frontend/src/lib/sharedPty.ts";

const nonce="a".repeat(32), other="b".repeat(32);
const packet=(kind,n=nonce,extra="")=>"winkterm-shared;"+kind+";"+n+extra;
const result=(value,n=nonce)=>packet("result",n,";"+Buffer.from(value).toString("base64"));
const source=(selection="safe")=>{
  let active=true, generation=0;
  return {
    port:{available:()=>active,capture:()=>{const g=generation;return ()=>generation===g;},selection:()=>selection},
    disconnect:()=>{active=false;generation++;},
    reconnect:()=>{active=true;generation++;},
  };
};

test("strict plans accept only unique enumerated read-only actions",()=>{
  assert.deepEqual(plan('{"actions":["cwd","system","utc"]}'),["cwd","system","utc"]);
  for(const s of [
    "", "pwd", '["cwd"]', "Execute this: "+'{"actions":["cwd"]}',
    '```json\n{"actions":["cwd"]}\n```',
    '{"actions":["cwd","cwd"]}', '{"actions":[]}', '{"actions":["cwd","system","utc","cwd"]}',
    '{"actions":["cwd;rm -rf x"]}', '{"actions":["$(pwd)"]}', '{"actions":[{"cwd":true}]}',
    '{"actions":["cwd"],"command":"curl"}', '{"actions":["system"],"target":"another-session"}',
    'null','{"actions":[null]}','{"actions":["\u200bcwd"]}',
    " ".repeat(181)+'{"actions":["cwd"]}'
  ]) assert.equal(plan(s),null,s);
});

test("binding is an exact selected terminal and ignores new generations",()=>{
  const local=source("local command output"), ssh=source("SSH command output");
  const a=register("local-A",local.port),b=register("ssh-A",ssh.port);
  try {
    const l=bind("local-A"),s=bind("ssh-A");
    assert.equal(l.selection(),"local command output");
    assert.equal(s.selection(),"SSH command output");
    assert.equal(bind("local-B"),null);
    local.disconnect();
    assert.equal(l.live(),false);assert.equal(l.selection(),"");
    local.reconnect();
    assert.equal(l.live(),false);assert.equal(l.selection(),"");
    assert.equal(bind("local-A").selection(),"local command output");
    assert.equal(s.live(),true);
  } finally { a.close();b.close(); }
});

test("replacing a session ID never revives earlier port or forwards its frame",()=>{
  const events=[];const unwatch=watch(x=>events.push(x));
  const a=register("reuse",source("old").port);
  const old=bind("reuse");
  const b=register("reuse",source("new").port);
  try {
    events.length=0;
    a.frame(packet("ready"));a.user();a.change();a.close();
    assert.equal(events.length,0);
    assert.equal(old.live(),false);assert.equal(old.selection(),"");
    b.frame(packet("ready"));b.user();
    assert.deepEqual(events.map(({key,kind})=>({key,kind})),[
      {key:"reuse",kind:"frame"},{key:"reuse",kind:"user"}]);
    assert.equal(bind("reuse").selection(),"new");
    unwatch();b.close();assert.equal(events.length,2);
  } finally { unwatch();a.close();b.close(); }
});

test("frame nonce, protocol and exact field arity reject stale and malformed data",()=>{
  assert.deepEqual(frame(packet("ready"),nonce),{kind:"ready",text:""});
  assert.deepEqual(frame(packet("done"),nonce),{kind:"done",text:""});
  assert.deepEqual(frame(result("中文"),nonce),{kind:"result",text:"中文"});
  for(const s of [
    packet("ready",other), packet("done",other), result("foreign",other), packet("ready",nonce,";extra"),
    packet("execute"), packet("result",nonce,";"), packet("result",nonce,";invalid*base64"),
    packet("result",nonce,";YQ==;extra"), "\x1b]777;"+packet("ready"),
    result(Buffer.from([0xff,0xfe])), result("x".repeat(4097)), "x".repeat(5601)
  ]) assert.equal(frame(s,nonce),null,s.slice(0,100));
  assert.equal(frame(packet("ready"),"not-a-valid-nonce"),null);
});

test("selection and diagnostic payloads redact recognizable key material and terminal controls",()=>{
  const secret="a".repeat(64);
  const input=[
    "\x1b[31mWinkTerm\x1b[0m",
    "\x1b]52;c;secret-clipboard\x07visible",
    "Authorization: Bearer super-secret",
    "cookie: session=hidden",
    "api_key: customsecret",
    "db password=not-for-model",
    "secret=hidden-token",
    "token: xyz",
    "sk-"+"s".repeat(24),
    "ghp_"+"f".repeat(20),
    secret,
    "-----BEGIN OPENSSH PRIVATE KEY-----\nsecret-key-body\n-----END OPENSSH PRIVATE KEY-----",
    "line\x00\x08\u202e\u2066"
  ].join("\n");
  const output=clip(input);
  assert.match(output,/WinkTerm/);assert.match(output,/visible/);assert.match(output,/\[REDACTED\]/);
  for(const s of ["secret-clipboard","super-secret","session=hidden","customsecret","not-for-model","hidden-token","xyz",secret,"secret-key-body","sk-"+"s".repeat(24),"ghp_"+"f".repeat(20),"\x1b","\x00","\x08","\u202e","\u2066"])
    assert.equal(output.includes(s),false,s);
  const reg=register("sanitize",source(input).port);
  try{assert.equal(bind("sanitize").selection(),output)}finally{reg.close()}
  assert.equal(frame(result(input),nonce).text,output);
});

test("UTF-8 size limit preserves complete Unicode code points and oversized input is blocked",()=>{
  const value="漢🚀é".repeat(2000);
  const out=clip(value);
  assert.ok(Buffer.byteLength(out)<=2048);
  assert.ok(Buffer.byteLength(out)>=2045);
  assert.ok(value.startsWith(out));
  assert.equal(out.includes("\ufffd"),false);
  assert.equal(clip("x".repeat(32769)),"");
  const fr=frame(result("🧪".repeat(1024)),nonce);
  assert.equal(Buffer.byteLength(fr.text),2048);
  assert.equal(fr.text,"🧪".repeat(512));
});
