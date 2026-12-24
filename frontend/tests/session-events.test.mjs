import test from "node:test";
import assert from "node:assert/strict";
import { parseSessions, SessionEventParser } from "../src/lib/sessionEvents.ts";
const local = {id:"terminal-1",session_id:"terminal-1",type:"local",user_visible:true};
const ssh = {id:"ssh-1",session_id:"ssh-1",type:"ssh",user_visible:true};
test("fragmented snapshots and heartbeat use bounded exact inventory",()=>{
  const snapshots=[], beats=[];
  const parser=new SessionEventParser(rows=>snapshots.push(rows),()=>beats.push(true));
  const message='event: snapshot\r\ndata: '+JSON.stringify({sessions:[ssh,local]})+'\r\n\r\nevent: heartbeat\ndata: {}\n\n';
  for(const c of message)parser.push(c);
  assert.deepEqual(snapshots,[[{id:"terminal-1",type:"local"},{id:"ssh-1",type:"ssh"}]]);
  assert.equal(beats.length,1);
});
test("inventory refuses capability, duplicates, unrecognized and oversized rows",()=>{
  for(const bad of [{...ssh,connection_id:"secret"},{...local,id:"../bad"},{...local,user_visible:false}])
    assert.throws(()=>parseSessions({sessions:[bad]}));
  assert.throws(()=>parseSessions({sessions:[local,local]}));
  assert.throws(()=>parseSessions({sessions:Array(129).fill(local)}));
});
test("malformed events do not dispatch; unknown fields and overlong frames fail",()=>{
  for(const invalid of ["event: other\ndata: {}\n\n","event: snapshot\ndata: nope\n\n",
    "event: heartbeat\ndata: {\"token\":\"secret\"}\n\n","event: heartbeat\ndata: {}\nretry: 0\n\n",
    "data: "+"x".repeat(70000)]) {
    let seen=0;const parser=new SessionEventParser(()=>seen++,()=>seen++);
    assert.throws(()=>parser.push(invalid));assert.equal(seen,0);
  }
});
