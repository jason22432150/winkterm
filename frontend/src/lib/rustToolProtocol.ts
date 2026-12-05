// Rust tool protocol, deliberately separate from the Python tool events.
// Ephemeral state only: never serialize to history or localStorage.
export type ToolMode = "craft" | "ask";
export type ExecutionScope = "preview_only" | "independent_local" | "independent_ssh";
export type ToolTarget =
  | { type: "local"; session_id: string }
  | { type: "ssh"; session_id: string; connection_id: string };
export type ByteRange = { start: number; end: number };
export type AnalysisSelection = {
  question: string; stdout: ByteRange | null; stderr: ByteRange | null; consent: boolean;
};
export type ToolPhase = "previewing" | "approval" | "deciding" | "executing" |
  "rejected" | "completed" | "analysis_pending" | "analyzing" | "finished";
export type RustToolState = {
  phase: ToolPhase; mode: ToolMode; convId: string;
  target: ToolTarget | null; scope: ExecutionScope;
  provider?: string; model?: string; approvalId?: string; command?: string;
  previewText?: string; available?: boolean; cwd?: string; notice?: string;
  expiresAt?: number; approved?: boolean; stdout?: Uint8Array; stderr?: Uint8Array;
  exitCode?: number | null; resultExpiresAt?: number;
  status?: string; message?: string; answer?: string;
};
type Wire = Record<string, unknown>;
const size = (text: string) => new TextEncoder().encode(text).length;
const validId = (value: unknown, max = 80): value is string =>
  typeof value === "string" && value.length > 0 && value.length <= max && /^[A-Za-z0-9_-]+$/.test(value);
const uuid = (value: unknown): value is string =>
  typeof value === "string" && /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(value);
function check(condition: unknown, message = "Invalid Rust tool response"): asserts condition {
  if (!condition) throw new Error(message);
}
function text(value: unknown, limit: number): value is string {
  return typeof value === "string" && size(value) <= limit;
}
function readTarget(value: unknown): ToolTarget {
  check(value && typeof value === "object");
  const t = value as Wire;
  check(validId(t.session_id));
  if (t.type === "local") {
    check(Object.keys(t).length === 2);
    return { type: "local", session_id: t.session_id };
  }
  check(t.type === "ssh" && validId(t.connection_id) && Object.keys(t).length === 3);
  return { type: "ssh", session_id: t.session_id, connection_id: t.connection_id };
}
function equalTarget(a: ToolTarget | null, b: ToolTarget): boolean {
  return !!a && a.type === b.type && a.session_id === b.session_id &&
    (a.type === "local" || (b.type === "ssh" && a.connection_id === b.connection_id));
}
export function beginRustTool(mode: ToolMode, convId: string, content: string,
  target: ToolTarget | null, scope: ExecutionScope): {state: RustToolState; request: Wire} {
  check((mode === "ask" || mode === "craft") && validId(convId, 128), "Invalid tool mode or conversation");
  check(text(content, 32768) && content.trim(), "Invalid tool prompt");
  const selected = target === null ? null : readTarget(target);
  check(scope === "preview_only" || (scope === "independent_local" && selected?.type === "local") ||
    (scope === "independent_ssh" && selected?.type === "ssh"), "Execution scope does not match target");
  return {
    state: { phase: "previewing", mode, convId, target: selected, scope },
    request: { type: "preview_tool", mode, conv_id: convId, content, target: selected, scope },
  };
}
export function rustToolBusy(state: RustToolState | null): boolean {
  return !!state && !["completed", "finished"].includes(state.phase);
}
export function rustToolDecision(state: RustToolState, approved: boolean, now: number):
  {state: RustToolState; request: Wire} {
  check(state.phase === "approval" && state.approvalId && now < (state.expiresAt ?? 0),
    "Tool approval unavailable or expired");
  // Inert approvals may be acknowledged but never converted into execution.
  return {
    state: { ...state, phase: "deciding", approved },
    request: { type: "tool_decision", approval_id: state.approvalId, approved, scope: state.scope },
  };
}
function decodeOutput(value: unknown): Uint8Array {
  check(typeof value === "string" && value.length <= 43692 &&
    /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(value));
  const raw = atob(value);
  check(raw.length <= 32768 && btoa(raw) === value);
  return Uint8Array.from(raw, char => char.charCodeAt(0));
}
export function selectedOutput(bytes: Uint8Array | undefined, range: ByteRange): string {
  check(bytes && Number.isSafeInteger(range.start) && Number.isSafeInteger(range.end) &&
    range.start >= 0 && range.end > range.start && range.end <= bytes.length &&
    range.end - range.start <= 8192, "Invalid output byte range");
  // Never silently replace invalid UTF-8 or split a multibyte character.
  return new TextDecoder("utf-8", {fatal: true, ignoreBOM: true}).decode(bytes.subarray(range.start, range.end));
}
export function rustAnalysisRequest(state: RustToolState, selection: AnalysisSelection, now: number):
  {state: RustToolState; request: Wire} {
  check(state.phase === "completed" && state.approvalId && now < (state.resultExpiresAt ?? 0),
    "Completed result unavailable or expired");
  check(selection.consent === true && text(selection.question, 2048) && selection.question.trim(),
    "Explicit output sharing consent and question required");
  check(selection.stdout !== null || selection.stderr !== null, "Select output to share");
  const stdout = selection.stdout === null ? null : selectedOutput(state.stdout, selection.stdout);
  const stderr = selection.stderr === null ? null : selectedOutput(state.stderr, selection.stderr);
  // Conservative local cap; backend also counts its fixed instruction prefix.
  check(size(JSON.stringify({question: selection.question, exit_code: state.exitCode, stdout, stderr})) <= 32000,
    "Select a smaller output range");
  return {
    state: {...state, phase:"analysis_pending", resultExpiresAt: undefined},
    request: {type:"analyze_result", selection:{
      approval_id:state.approvalId, question:selection.question,
      stdout:selection.stdout === null ? null : {...selection.stdout},
      stderr:selection.stderr === null ? null : {...selection.stderr}, consent:true,
    }},
  };
}
export function isRustToolEvent(value: unknown): boolean {
  return !!value && typeof value === "object" && typeof (value as Wire).type === "string" &&
    String((value as Wire).type).startsWith("tool_");
}
export function applyRustToolEvent(state: RustToolState, value: unknown, now: number): RustToolState {
  check(value && typeof value === "object");
  const e = value as Wire;
  const previewMatch = () => e.mode === state.mode && e.conv_id === state.convId;
  const approvalMatch = () => !!state.approvalId && e.approval_id === state.approvalId;
  switch (e.type) {
    case "tool_preview_start":
      check(state.phase === "previewing" && !state.provider && previewMatch() &&
        text(e.provider, 32) && e.provider.length > 0 && text(e.model, 160) && e.model.length > 0);
      return {...state, provider:e.provider, model:e.model};
    case "tool_preview":
    case "tool_preview_text":
      check(state.phase === "previewing" && state.provider && previewMatch());
      if (e.type === "tool_preview") {
        check(state.target === null && text(e.command, 4096) && e.command.trim());
        return {...state, phase:"finished", command:e.command, status:"preview_only"};
      }
      check(text(e.content, 65536));
      return {...state, phase:"finished", previewText:e.content, status:"preview_text"};
    case "tool_approval": {
      check(state.phase === "previewing" && state.provider && previewMatch() && uuid(e.approval_id) &&
        e.tool === "terminal_exec" && e.scope === state.scope &&
        text(e.command, 4096) && e.command.trim() && typeof e.execution_available === "boolean" &&
        e.expires_in_seconds === 60);
      const target = readTarget(e.target);
      check(equalTarget(state.target, target) && e.terminal_id === target.session_id);
      check(!e.execution_available || state.scope !== "preview_only");
      check(e.execution_cwd === undefined || (state.scope === "independent_local" &&
        e.execution_available && text(e.execution_cwd, 4096) && e.execution_cwd.length > 0));
      check(!(state.scope === "independent_local" && e.execution_available) || !!e.execution_cwd);
      check(e.execution_notice === undefined || (state.scope === "independent_ssh" && text(e.execution_notice, 4096)));
      check(state.scope !== "independent_ssh" || typeof e.execution_notice === "string");
      return {...state, phase:"approval", approvalId:e.approval_id, command:e.command,
        available:e.execution_available, cwd:e.execution_cwd as string | undefined,
        notice:e.execution_notice as string | undefined, expiresAt:now+60000};
    }
    case "tool_approval_result": {
      check(approvalMatch() && ["approval","deciding"].includes(state.phase));
      if (e.status === "execution_started" || e.status === "execution_queued") {
        check(state.phase === "deciding" && state.approved === true && state.available === true &&
          (e.status === "execution_started" ? state.scope === "independent_local" : state.scope === "independent_ssh"));
        return {...state, phase:"executing", status:e.status};
      }
      if (e.status === "execution_rejected") {
        check(state.phase === "deciding" && state.approved === true && state.available === true);
        return {...state, phase:"rejected", status:e.status};
      }
      check(typeof e.status === "string" && ["approved_not_executed","denied","invalidated","expired","cancelled"].includes(e.status));
      check(e.status !== "approved_not_executed" || (state.approved === true && !state.available));
      return {...state, phase:"finished", status:e.status};
    }
    case "tool_execution_output": {
      check(approvalMatch() && state.phase === "executing" && e.encoding === "base64");
      if (e.stream === "stdout") {
        check(state.stdout === undefined && state.stderr === undefined);
        return {...state, stdout:decodeOutput(e.data)};
      }
      check(e.stream === "stderr" && state.stdout !== undefined && state.stderr === undefined);
      return {...state, stderr:decodeOutput(e.data)};
    }
    case "tool_execution_result":
      check(approvalMatch() && ["executing","rejected"].includes(state.phase) &&
        (e.exit_code === null || (typeof e.exit_code === "number" && Number.isInteger(e.exit_code) &&
          e.exit_code >= -2147483648 && e.exit_code <= 2147483647)) &&
        (e.message === undefined || text(e.message, 4096)));
      if (e.status === "completed") {
        check(state.phase === "executing" && state.stdout !== undefined && state.stderr !== undefined);
        return {...state, phase:"completed", status:"completed", exitCode:e.exit_code as number | null,
          resultExpiresAt:now+120000};
      }
      check(typeof e.status === "string" && ["failed","invalidated","cancellation_requested"].includes(e.status) && e.exit_code === null);
      return {...state, phase:"finished", status:e.status, stdout:undefined, stderr:undefined,
        message:e.message as string | undefined};
    case "tool_analysis_start":
      check(approvalMatch() && state.phase === "analysis_pending" &&
        e.provider === state.provider && e.model === state.model);
      return {...state, phase:"analyzing"};
    case "tool_analysis_result":
      check(approvalMatch() && ["analysis_pending","analyzing"].includes(state.phase) &&
        (e.message === undefined || text(e.message, 4096)));
      if (e.status === "completed") {
        check(state.phase === "analyzing" && text(e.content, 8192) && e.content.trim());
        return {...state, phase:"finished", status:"analysis_completed", answer:e.content};
      }
      check(typeof e.status === "string" && ["failed","invalidated","cancelled"].includes(e.status) && e.content === undefined);
      return {...state, phase:"finished", status:"analysis_"+e.status, message:e.message as string | undefined};
    default:
      throw new Error("Unsupported Rust tool event");
  }
}


// A single socket owns this ephemeral state. Update synchronously before sending
// so batched React renders cannot replay a decision or analysis request.
export class RustToolSession {
  private value: RustToolState | null = null;
  private readonly publish: (state: RustToolState | null) => void;
  constructor(publish: (state: RustToolState | null) => void) {
    this.publish = publish;
  }
  get current(): RustToolState | null { return this.value; }
  get busy(): boolean { return rustToolBusy(this.value); }
  private update(value: RustToolState | null) {
    this.value = value;
    this.publish(value);
  }
  reset() { if (this.value !== null) this.update(null); }
  private submit(next: {state: RustToolState; request: Wire}, send: (request: Wire) => void) {
    this.update(next.state);
    try { send(next.request); }
    catch (error) { this.reset(); throw error; }
  }
  start(mode: ToolMode, convId: string, content: string, target: ToolTarget | null,
    scope: ExecutionScope, send: (request: Wire) => void) {
    check(!this.busy, "Rust tool operation already active");
    this.submit(beginRustTool(mode, convId, content, target, scope), send);
  }
  decide(id: string, approved: boolean, now: number, send: (request: Wire) => void) {
    check(this.value && this.value.approvalId === id, "Stale tool approval");
    this.submit(rustToolDecision(this.value, approved, now), send);
  }
  analyze(id: string, selection: AnalysisSelection, now: number, send: (request: Wire) => void) {
    check(this.value && this.value.approvalId === id, "Stale tool result");
    this.submit(rustAnalysisRequest(this.value, selection, now), send);
  }
  receive(event: unknown, now: number) {
    check(this.value, "Unexpected Rust tool event");
    this.update(applyRustToolEvent(this.value, event, now));
  }
}


// Keep control characters inert and preserve an exact mapping from displayed
// UTF-16 boundaries to the original UTF-8 byte positions. CR is escaped so
// textarea newline normalization cannot alter the selection offsets.
export function displayToolText(value: string): string {
  return value.replace(/[\x00-\x08\x0b-\x1f\x7f-\x9f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g,
    c => "\\u" + c.charCodeAt(0).toString(16).padStart(4,"0"));
}
export function displayedOutputRange(bytes: Uint8Array, start: number, end: number): ByteRange {
  check(Number.isSafeInteger(start) && Number.isSafeInteger(end) && start >= 0 && end > start,
    "Select nonempty output");
  const original = new TextDecoder("utf-8", {fatal:true, ignoreBOM:true}).decode(bytes);
  const encoder = new TextEncoder();
  let displayed = 0, offset = 0;
  let a: number | undefined = start === 0 ? 0 : undefined;
  let b: number | undefined;
  for (const character of original) {
    displayed += displayToolText(character).length;
    offset += encoder.encode(character).length;
    if (displayed === start) a = offset;
    if (displayed === end) { b = offset; break; }
  }
  check(a !== undefined && b !== undefined && b > a && b-a <= 8192,
    "Select complete characters, at most 8192 bytes per stream");
  return {start:a,end:b};
}
