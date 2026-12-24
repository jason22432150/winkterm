import test from "node:test";
import assert from "node:assert/strict";
import { chatApiOrigin, chatEngine, rustChatUrl } from "../src/lib/chatTransport.ts";

test("explicit Rust and legacy Python health, unknown fails closed", () => {
  assert.equal(chatEngine({status:"ok",engine:"rust",version:"0.5"}), "rust");
  assert.equal(chatEngine({status:"ok",version:"0.4"}), "python");
  for (const value of [null,{}, {status:"ok"}, {status:"ok",engine:"other",version:"1"}, {status:"error",engine:"rust"}]) {
    assert.throws(() => chatEngine(value));
  }
});
test("Rust ticket URL derives from exact API origin, not permanent key", () => {
  const ticket = "0f3e2775-5414-44f3-a223-6af672608ea6";
  assert.equal(rustChatUrl("https://example.test:8443",ticket),
    "wss://example.test:8443/ws/chat?ticket="+ticket);
  assert.equal(rustChatUrl("http://127.0.0.1:8000",ticket),
    "ws://127.0.0.1:8000/ws/chat?ticket="+ticket);
  assert.throws(() => rustChatUrl("https://example.test","permanent-key"));
});
test("API origin mismatch and embedded credentials fail closed", () => {
  const page = "http://127.0.0.1:3000/";
  assert.equal(chatApiOrigin(page,"http://127.0.0.1:8000","http://127.0.0.1:8000/"),"http://127.0.0.1:8000");
  assert.throws(() => chatApiOrigin(page,"http://127.0.0.1:8000","http://127.0.0.1:9000"));
  assert.throws(() => chatApiOrigin(page,"https://a:b@example.test","https://a:b@example.test"));
});

import { beginRustTool, applyRustToolEvent, rustToolDecision, rustAnalysisRequest,
  rustToolBusy, selectedOutput, isRustToolEvent } from "../src/lib/rustToolProtocol.ts";

const aid = "0f3e2775-5414-44f3-a223-6af672608ea6";
const local = {type:"local",session_id:"local-1"};
const ssh = {type:"ssh",session_id:"ssh-1",connection_id:"conn-1"};
const now = 1000;
const eventFor = (type, fields) => ({type, ...fields});
const begin = (target = local, scope = "independent_local") =>
  beginRustTool("ask","conv-1","inspect disk",target,scope);
function approval(target = local, scope = "independent_local", available = true) {
  let state = begin(target,scope).state;
  state = applyRustToolEvent(state,{type:"tool_preview_start",mode:"ask",conv_id:"conv-1",
    provider:"openai",model:"fixture"},now);
  const notice = {type:"tool_approval",mode:"ask",conv_id:"conv-1",approval_id:aid,
    target,terminal_id:target.session_id,tool:"terminal_exec",command:"df -h",
    expires_in_seconds:60,scope,execution_available:available};
  if (scope === "independent_local" && available) notice.execution_cwd = "/tmp";
  if (scope === "independent_ssh") notice.execution_notice = "PTY pauses; cancellation may close connection";
  return {state:applyRustToolEvent(state,notice,now), before:state, notice};
}
function executing(target = local, scope = "independent_local") {
  const state = rustToolDecision(approval(target,scope).state,true,now).state;
  return applyRustToolEvent(state,{type:"tool_approval_result",approval_id:aid,
    status:scope === "independent_local" ? "execution_started" : "execution_queued"},now);
}
function completed() {
  let state = executing();
  for (const [stream, data] of [["stdout","5Lit5paH"],["stderr","YmFkIGhpZGRlbg=="]]) {
    state = applyRustToolEvent(state,{type:"tool_execution_output",approval_id:aid,
      stream,encoding:"base64",data},now);
  }
  return applyRustToolEvent(state,{type:"tool_execution_result",approval_id:aid,
    status:"completed",exit_code:7},now);
}

test("Rust explicit preview target and scope; no implicit execution", () => {
  assert.equal(isRustToolEvent({type:"tool_approval"}),true);
  assert.equal(isRustToolEvent({type:"token"}),false);
  assert.deepEqual(begin().request,{type:"preview_tool",mode:"ask",conv_id:"conv-1",
    content:"inspect disk",target:local,scope:"independent_local"});
  assert.throws(() => begin(ssh,"independent_local"));
  assert.throws(() => begin(null,"independent_ssh"));
  assert.throws(() => begin({...local,connection_id:"extra"},"preview_only"));
  const preview = begin(null,"preview_only").state;
  const started = applyRustToolEvent(preview,{type:"tool_preview_start",mode:"ask",
    conv_id:"conv-1",provider:"openai",model:"fixture"},now);
  const done = applyRustToolEvent(started,{type:"tool_preview",mode:"ask",
    conv_id:"conv-1",command:"df -h"},now);
  assert.equal(done.phase,"finished");
  assert.equal(rustToolBusy(done),false);
  assert.throws(() => rustToolDecision(done,true,now));
});

test("approval binds target, mode, scope, ID and exact one-shot decision", () => {
  const {state,before,notice} = approval();
  for (const changed of [{scope:"preview_only"},{conv_id:"other"},
    {target:{...local,session_id:"different"}},{execution_cwd:undefined},
    {approval_id:"not-a-uuid"},{expires_in_seconds:600}]) {
    assert.throws(() => applyRustToolEvent(before,{...notice,...changed},now));
  }
  assert.equal(rustToolBusy(state),true);
  const decision = rustToolDecision(state,true,now);
  assert.deepEqual(decision.request,{type:"tool_decision",approval_id:aid,
    approved:true,scope:"independent_local"});
  assert.throws(() => rustToolDecision(decision.state,true,now));
  assert.throws(() => rustToolDecision(state,true,now+60000));
  assert.throws(() => applyRustToolEvent(decision.state,{type:"tool_approval_result",
    approval_id:aid,status:"execution_queued"},now));
  const denied = rustToolDecision(state,false,now).state;
  assert.throws(() => applyRustToolEvent(denied,{type:"tool_approval_result",
    approval_id:aid,status:"execution_started"},now));
  const inert = rustToolDecision(approval(local,"independent_local",false).state,true,now).state;
  assert.equal(applyRustToolEvent(inert,{type:"tool_approval_result",approval_id:aid,
    status:"approved_not_executed"},now).phase,"finished");
  assert.throws(() => applyRustToolEvent(inert,{type:"tool_approval_result",approval_id:aid,
    status:"execution_started"},now));
  assert.equal(executing(ssh,"independent_ssh").status,"execution_queued");
});

test("execution outputs are strict bounded raw bytes and require both streams", () => {
  let state = executing();
  const output = (stream,data,id=aid) => ({type:"tool_execution_output",approval_id:id,stream,encoding:"base64",data});
  assert.throws(() => applyRustToolEvent(state,output("stderr",""),now));
  assert.throws(() => applyRustToolEvent(state,output("stdout","bad!"),now));
  assert.throws(() => applyRustToolEvent(state,output("stdout","Zh=="),now)); // noncanonical
  assert.throws(() => applyRustToolEvent(state,output("stdout",btoa("x".repeat(32769))),now));
  assert.throws(() => applyRustToolEvent(state,output("stdout","","other"),now));
  state = applyRustToolEvent(state,output("stdout",btoa("x".repeat(32768))),now);
  assert.equal(state.stdout.length,32768);
  assert.throws(() => applyRustToolEvent(state,output("stdout",""),now));
  assert.throws(() => applyRustToolEvent(state,{type:"tool_execution_result",approval_id:aid,
    status:"completed",exit_code:0},now));
  const stopped = applyRustToolEvent(state,{type:"tool_execution_result",approval_id:aid,
    status:"cancellation_requested",exit_code:null},now);
  assert.equal(stopped.stdout,undefined);
  assert.equal(stopped.phase,"finished");
  assert.equal(completed().exitCode,7);
});

test("analysis validates byte ranges, UTF-8, consent and one-shot route binding", () => {
  const state = completed();
  assert.equal(selectedOutput(state.stdout,{start:0,end:3}),"中");
  assert.throws(() => selectedOutput(state.stdout,{start:1,end:3}));
  assert.throws(() => selectedOutput(Uint8Array.of(255),{start:0,end:1}));
  const selection = {question:"why?",stdout:null,stderr:{start:0,end:3},consent:true};
  assert.throws(() => rustAnalysisRequest(state,{...selection,consent:false},now));
  assert.throws(() => rustAnalysisRequest(state,{...selection,stderr:null},now));
  assert.throws(() => rustAnalysisRequest(state,{...selection,stderr:{start:0,end:99}},now));
  assert.throws(() => rustAnalysisRequest(state,selection,now+120000));
  const analysis = rustAnalysisRequest(state,selection,now);
  assert.deepEqual(analysis.request,{type:"analyze_result",selection:{
    approval_id:aid,...selection}});
  assert.ok(!JSON.stringify(analysis.request).includes("hidden"));
  assert.throws(() => rustAnalysisRequest(analysis.state,selection,now));
  const start = {type:"tool_analysis_start",approval_id:aid,provider:"openai",model:"fixture"};
  assert.throws(() => applyRustToolEvent(analysis.state,{...start,model:"other"},now));
  const running = applyRustToolEvent(analysis.state,start,now);
  assert.throws(() => applyRustToolEvent(running,{type:"tool_analysis_result",approval_id:aid,
    status:"completed",content:"x".repeat(8193)},now));
  const done = applyRustToolEvent(running,{type:"tool_analysis_result",approval_id:aid,
    status:"completed",content:"分析完成"},now);
  assert.equal(done.answer,"分析完成");
  assert.equal(rustToolBusy(done),false);
  assert.throws(() => rustAnalysisRequest(done,selection,now));
});


import { RustToolSession } from "../src/lib/rustToolProtocol.ts";

test("Rust socket tool session publishes synchronously and rejects duplicate actions", () => {
  const published = [], requests = [];
  const session = new RustToolSession(value => published.push(value));
  const send = request => requests.push(request);
  session.start("ask","conv-1","inspect disk",local,"independent_local",send);
  assert.equal(session.current.phase,"previewing");
  assert.throws(() => session.start("ask","conv-1","second",local,"independent_local",send));
  const {notice} = approval();
  session.receive({type:"tool_preview_start",mode:"ask",conv_id:"conv-1",provider:"openai",model:"fixture"},now);
  session.receive(notice,now);
  assert.throws(() => session.decide("old",true,now,send));
  session.decide(aid,true,now,request => {
    assert.equal(session.current.phase,"deciding");
    assert.throws(() => session.decide(aid,true,now,send));
    send(request);
  });
  session.receive({type:"tool_approval_result",approval_id:aid,status:"execution_started"},now);
  for (const [stream,data] of [["stdout","5Lit5paH"],["stderr",""]]) {
    session.receive({type:"tool_execution_output",approval_id:aid,stream,encoding:"base64",data},now);
  }
  session.receive({type:"tool_execution_result",approval_id:aid,status:"completed",exit_code:0},now);
  const selection = {question:"Explain",stdout:{start:0,end:6},stderr:null,consent:true};
  assert.throws(() => session.analyze("old",selection,now,send));
  assert.throws(() => session.analyze(aid,{...selection,consent:false},now,send));
  session.analyze(aid,selection,now,request => {
    assert.equal(session.current.phase,"analysis_pending");
    assert.throws(() => session.analyze(aid,selection,now,send));
    send(request);
  });
  assert.equal(requests.length,3);
  session.reset();
  assert.equal(published.at(-1),null);
  assert.equal(session.busy,false);
  assert.throws(() => session.receive({type:"tool_analysis_result",approval_id:aid,status:"completed",content:"late"},now));
});

test("Rust socket tool session discards grants on send failure or reset", () => {
  const session = new RustToolSession(() => {});
  assert.throws(() => session.start("ask","conv-1","inspect",local,"independent_local",() => { throw Error("offline"); }));
  assert.equal(session.current,null);
  session.start("ask","conv-1","inspect",local,"independent_local",() => {});
  session.receive({type:"tool_preview_start",mode:"ask",conv_id:"conv-1",provider:"openai",model:"fixture"},now);
  session.receive(approval().notice,now);
  session.reset();
  assert.throws(() => session.decide(aid,true,now,() => assert.fail("stale send")));
  assert.equal(session.current,null);
});


test("displayed output highlight maps exact UTF-8 boundaries", async () => {
  const {displayToolText, displayedOutputRange, selectedOutput} = await import("../src/lib/rustToolProtocol.ts");
  const bytes = new TextEncoder().encode("A中😀\r\n\u001bZ");
  assert.equal(displayToolText("A中😀\r\n\u001bZ"), "A中😀\\u000d\n\\u001bZ");
  const range = displayedOutputRange(bytes, 1, 4);
  assert.deepEqual(range,{start:1,end:8});
  assert.equal(selectedOutput(bytes,range),"中😀");
  assert.deepEqual(displayedOutputRange(bytes,4,10),{start:8,end:9});
  assert.throws(()=>displayedOutputRange(bytes,2,3)); // split surrogate
  assert.throws(()=>displayedOutputRange(bytes,4,5)); // split escaped CR
  assert.throws(()=>displayedOutputRange(Uint8Array.of(255),0,1));
  assert.throws(()=>displayedOutputRange(new TextEncoder().encode("a".repeat(8193)),0,8193));
});

import { reviewerDestination, sameReviewer, reviewPayload } from "../src/lib/rustReviewer.ts";
test("reviewer requires explicit read-only destination and bounded consented input", () => {
  const route = {mode:"reviewer",status:"configured",configured:{provider:"openai",model:"fixture",approval:"read_only"},effective:{provider:"openai",model:"fixture"}};
  const revision = "11111111-1111-4111-8111-111111111111:1";
  const inventory = {enabled:true,routes:[route],reviewer_revision:revision};
  const destination = reviewerDestination(inventory);
  assert.deepEqual(destination,{provider:"openai",model:"fixture",revision});
  assert.equal(reviewerDestination({...inventory,reviewer_revision:null}),null);
  assert.equal(sameReviewer(destination,reviewerDestination({...inventory,reviewer_revision:revision.replace(":1",":2")})),false);
  assert.equal(reviewerDestination({...inventory,routes:[{...route,configured:{...route.configured,approval:"deny"}}]}),null);
  assert.equal(reviewerDestination({...inventory,routes:[route,route]}),null);
  assert.equal(sameReviewer(destination,{provider:"openai",model:"other",revision}),false);
  assert.deepEqual(reviewPayload(destination,"Review this","fixture review material",true),{provider:"openai",model:"fixture",revision,question:"Review this",material:"fixture review material",consent:true});
  assert.equal(reviewPayload(destination,"why","data",false),null);
  assert.equal(reviewPayload(destination,"why","中".repeat(2731),true),null);
  assert.equal(reviewPayload(destination,"why","\0".repeat(8192),true),null);
});
