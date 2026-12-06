# Agent Worker Protocol v1 — Parser implementation note (M3.2d.4f)

The first parser implementation chooses **4-byte unsigned big-endian length
prefix + UTF-8 JSON payload**. Newline-delimited JSON is not accepted on the
same stream. A frame length is the payload byte count and excludes the
4-byte header.

## Initial defensive limits

- Maximum JSON frame: 1 MiB.
- Maximum read chunk passed to the incremental decoder: 64 KiB.
- Empty frames are invalid.
- EOF is valid only between complete frames; a partial header or payload is
  a protocol truncation fault.
- Unknown envelope fields are rejected; protocol identifier and major
  version must match exactly.
- The run_id must match the run attached to the transport.
- Worker sequence starts at 1 and must be contiguous and monotonic.
- Worker-originated event names are allowlisted. Controller-only events
  (tool.started, tool.completed, tool.failed, approval decisions,
  worker.stopping, worker.exited) are rejected if received from a Worker.
- A Worker cannot send controller commands.

These are initial implementation bounds, not measured production resource
profiles. They are deliberately conservative and must be reviewed with the
Worker supervisor before runtime enablement.

## Rust module

backend-rust/src/worker_protocol.rs provides:
- FrameDecoder for incremental framing;
- encode_frame for the matching writer format;
- strict Envelope parsing and run binding;
- direction-specific Worker message validation;
- SequenceGuard for duplicate/gap/replay detection.

The module is not wired into the HTTP server, terminal WebSocket, Worker
launcher or any external endpoint. No Worker process can be started through
this module.

## Verification scope

Unit tests cover fragmented header/payload, coalesced frames, zero/oversized
length, truncated EOF, oversized read chunks, strict envelope parsing,
unsupported version, run mismatch, duplicate/gapped sequence, forged
controller events and Worker command rejection. Native process, OS sandbox,
MCP and remote transport acceptance remain future work.

## R02 architecture review — open acceptance items

The current parser checks framing, envelope fields, event names and contiguous sequence numbers, and presence of request identifiers. It does not establish outstanding request correlation, logical ID replay protection, strict nested JSON duplicate-key handling, full payload schemas, handshake state or terminal stream-fault handling. Reopen M3.2d.4f for those tests and implementation before production launch. The initial byte bounds are provisional. Native process/IPC acceptance remains future work; OS sandbox is optional only by separate decision. See [process supervision](rust-agent-worker-sandbox.md).

## M3.2d.4f-R03 — Terminal framing faults and strict JSON

4d-R02 verified on 6bad9bd881f23cb5893a1c740da5f29f56da3482: Rust CI #343 (47636609103), Codex CI #93 (47636609166), attempt 1, both successful. R03 latches the first framing error, discards all frames from a failing feed, clears incomplete state, seals on clean or truncated EOF, and prevents resuming the same decoder. Direct envelope parsing independently rejects empty/oversized input, invalid UTF-8/JSON, trailing data, duplicate decoded object keys at all nesting levels, non-object payloads and control/whitespace timestamp bytes. Uses existing serde/serde_json with normal recursion limit and sanitized errors. Nine new regression tests and updated previous zero/oversize test. The timestamp remains diagnostic printable ASCII, not full RFC3339 validation. Atomicity is per feed, not retroactive across earlier accepted feeds; caller must terminate the run on any protocol/validation fault. Full typed payload schemas, handshake state, bounded logical ID replay protection and outstanding request correlation remain open for 4f-R04; do not mark 4f complete. No launch, authorization, route, dependency or Python change. CI pending.
