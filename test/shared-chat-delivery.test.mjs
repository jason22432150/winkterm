import { test } from "node:test";
import assert from "node:assert/strict";
import { sharedDelivery } from "../frontend/src/lib/sharedChatDelivery.mjs";
const turn = () => ({ id: "one", conv: "a", started: false, cancelled: false });
const start = { type: "start", conv_id: "a" };
const end = { type: "end", content: '{"actions":["cwd"]}' };
test("no proposal from streamed or mismatched events", () => {
  const t = turn();
  assert.equal(sharedDelivery(t, end, "a").answer, null);
  sharedDelivery(t, start, "a");
  assert.equal(
    sharedDelivery(t, { type: "token", content: end.content }, "a").answer,
    null
  );
  assert.equal(sharedDelivery(t, end, "b").answer, null);
  assert.deepEqual(sharedDelivery(t, end, "a").answer, {
    id: "one",
    text: end.content,
  });
});
test("stopping and malformed or late frames fail closed", () => {
  for (const type of ["stopped", "error"]) {
    const t = turn();
    sharedDelivery(t, start, "a");
    assert.equal(sharedDelivery(t, { ...end, type }, "a").answer, null);
  }
  const a = turn();
  sharedDelivery(a, { type: "start", conv_id: "other" }, "a");
  sharedDelivery(a, start, "a");
  assert.equal(sharedDelivery(a, end, "a").answer, null);
  const b = turn();
  sharedDelivery(b, start, "a");
  b.cancelled = true;
  assert.equal(sharedDelivery(b, end, "a").answer, null);
  const c = turn();
  sharedDelivery(c, start, "a");
  assert.equal(
    sharedDelivery(c, { ...end, content: "a".repeat(32769) }, "a").answer,
    null
  );
  assert.equal(sharedDelivery(null, end, "a"), null);
});
