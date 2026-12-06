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
