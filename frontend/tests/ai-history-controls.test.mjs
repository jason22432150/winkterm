import test from "node:test";
import assert from "node:assert/strict";
import { rustHistoryBlock } from "../src/lib/historyControls.ts";
const idle = { engine: "rust", isConnected:true, isStreaming:false, rustToolBusy:false, titleBusy:false };
test("idle Rust history accessible; blocked state reflects actual reply/tool, title or disconnected guards",()=>{
  assert.equal(rustHistoryBlock(idle),undefined);
  assert.equal(rustHistoryBlock({...idle,isStreaming:true}),"working");
  assert.equal(rustHistoryBlock({...idle,rustToolBusy:true}),"working");
  assert.equal(rustHistoryBlock({...idle,titleBusy:true}),"title");
  assert.equal(rustHistoryBlock({...idle,isConnected:false}),"disconnected");
  assert.equal(rustHistoryBlock({...idle,isConnected:false,isStreaming:true}),"disconnected");
  assert.equal(rustHistoryBlock({...idle,engine:"python",isConnected:false}),undefined);
});
