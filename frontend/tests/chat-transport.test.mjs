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
