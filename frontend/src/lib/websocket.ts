import { getApiBaseUrl, getWsBaseUrl } from "./config";
import { getAccessKey } from "./auth";
import { chatApiOrigin, chatEngine } from "./chatTransport";
import { terminalSocketBase, terminalSocketUrl, type TerminalBackend } from "./terminalTransport";

type MessageHandler = (data: string) => void;
type StatusHandler = (connected: boolean) => void;
type ReconnectFailedHandler = () => void;

const RECONNECT_DELAY_MS = 3000;
const MAX_RECONNECT_ATTEMPTS = 20;

// Debug logging utilities
const DEBUG = process.env.NODE_ENV === "development";
const log = {
  info: (msg: string, ...args: unknown[]) =>
    DEBUG && console.log(`[WS] ${new Date().toISOString()} ${msg}`, ...args),
  debug: (msg: string, ...args: unknown[]) =>
    DEBUG && console.log(`[WS] ${new Date().toISOString()} ${msg}`, ...args),
  warn: (msg: string, ...args: unknown[]) =>
    console.warn(`[WS] ${new Date().toISOString()} ${msg}`, ...args),
  error: (msg: string, ...args: unknown[]) =>
    console.error(`[WS] ${new Date().toISOString()} ${msg}`, ...args),
};

/**
 * WebSocket client: plain text passthrough.
 *
 * - send(data): send text directly to the WebSocket
 * - onMessage(handler): receive PTY output text
 */
export class TerminalWebSocket {
  private ws: WebSocket | null = null;
  private messageHandlers: MessageHandler[] = [];
  private statusHandlers: StatusHandler[] = [];
  private reconnectFailedHandlers: ReconnectFailedHandler[] = [];
  private reconnectAttempts = 0;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private intentionallyClosed = false;
  private connecting = false;
  private sessionId: string;
  private terminalType: "local" | "ssh";
  private sshConnectionId?: string;
  private readonly backend: TerminalBackend;
  private readonly accessKey: string;
  private generation = 0;
  private pending: AbortController | null = null;
  // Debug counters
  private _connectTime = 0;
  private _msgCount = 0;
  private _bytesReceived = 0;
  private _bytesSent = 0;

  constructor(
    backend: TerminalBackend,
    sessionId: string = "default",
    terminalType: "local" | "ssh" = "local",
    sshConnectionId?: string
  ) {
    this.backend = backend;
    this.accessKey = getAccessKey();
    this.sessionId = sessionId;
    this.terminalType = terminalType;
    this.sshConnectionId = sshConnectionId;
  }

  private scopeCurrent(): boolean {
    try {
      return getAccessKey() === this.accessKey &&
        chatApiOrigin(window.location.href, getApiBaseUrl(), this.backend.origin) === this.backend.origin &&
        !!terminalSocketBase(this.backend.origin, getWsBaseUrl());
    } catch { return false; }
  }

  connect(): void {
    if (!this.scopeCurrent()) {
      this.disconnect();
      this._notifyReconnectFailed();
      return;
    }
    this.intentionallyClosed = false;
    if (this.connecting || this.ws?.readyState === WebSocket.OPEN) {
      log.info("[connect] 已连接，跳过");
      return;
    }
    if (
      this.ws?.readyState === WebSocket.CONNECTING ||
      this.ws?.readyState === WebSocket.OPEN
    ) {
      log.info("[connect] 正在连接中，跳过");
      return;
    }
    this.connecting = true;
    const generation = ++this.generation;
    const abort = new AbortController();
    this.pending = abort;
    void this._connectWithTicket(generation, abort).finally(() => {
      if (this.generation === generation) {
        this.connecting = false;
        this.pending = null;
      }
    });
  }

  private async _connectWithTicket(generation: number, abort: AbortController): Promise<void> {
    const current = () => generation === this.generation && !this.intentionallyClosed && this.scopeCurrent();
    const timer = setTimeout(() => abort.abort(), 10000);
    try {
      const origin = this.backend.origin;
      const health = await fetch(new URL("/health", origin), {
        signal:abort.signal, credentials:"omit", redirect:"error", cache:"no-store",
      });
      if (!health.ok || chatEngine(await health.json()) !== this.backend.engine || !current())
        throw new Error("Terminal backend changed or unavailable");
      let ticket: unknown;
      if (this.backend.engine === "rust") {
        if (!this.accessKey) throw new Error("Terminal access key required");
        const response = await fetch(new URL("/api/auth/ws-ticket", origin), {
          method:"POST", signal:abort.signal, credentials:"same-origin", redirect:"error", cache:"no-store",
          headers:{"X-Access-Key":this.accessKey,"Content-Type":"application/json"},
          body:JSON.stringify({session_id:this.sessionId,terminal_type:this.terminalType,
            connection_id:this.terminalType==="ssh"?this.sshConnectionId:null}),
        });
        if (!response.ok) throw new Error("Terminal ticket rejected");
        const data = await response.json() as {ticket?:unknown;expires_in_seconds?:unknown};
        if (data.expires_in_seconds !== 30) throw new Error("Unexpected ticket lifetime");
        ticket = data.ticket;
      }
      if (abort.signal.aborted || !current()) return;
      // The Rust branch never falls back to a permanent query key, including
      // 404/405. Python is selected only by a positive health response.
      this._connect(terminalSocketUrl(this.backend, getWsBaseUrl(), this.sessionId,
        this.terminalType, this.sshConnectionId, this.accessKey, ticket));
    } catch {
      if (generation !== this.generation || this.intentionallyClosed) return;
      log.error("[connect] WebSocket authorization failed");
      if (this.scopeCurrent()) this._scheduleReconnect();
      else { this.disconnect(); this._notifyReconnectFailed(); }
    } finally { clearTimeout(timer); }
  }

  private _connect(wsUrl: string): void {
    if (!wsUrl) {
      log.warn("[_connect] WS_URL 为空，跳过");
      return;
    }
    this._cleanupWs();
    this._connectTime = Date.now();
    this._msgCount = 0;
    this._bytesReceived = 0;
    this._bytesSent = 0;

    let ws: WebSocket;
    try {
      ws = new WebSocket(wsUrl);
      log.info("[_connect] WebSocket 实例已创建");
    } catch {
      log.error("[_connect] 创建失败");
      this._notifyStatus(false);
      return;
    }

    ws.onopen = () => {
      if (this.ws !== ws || !this.scopeCurrent()) { this.disconnect(); return; }
      const duration = Date.now() - this._connectTime;
      log.info(`[onopen] 连接成功 (耗时 ${duration}ms)`);
      this.reconnectAttempts = 0;
      this._notifyStatus(true);
    };

    ws.onmessage = (event: MessageEvent<string>) => {
      if (this.ws !== ws || !this.scopeCurrent()) { this.disconnect(); return; }
      this._msgCount++;
      this._bytesReceived += event.data.length;
      // Log stats every 100 messages
      if (this._msgCount % 100 === 0) {
        log.info(
          `[onmessage] 统计: msgs=${this._msgCount}, rx=${this._bytesReceived}B, tx=${this._bytesSent}B`
        );
      }
      this._notifyMessage(event.data);
    };

    ws.onclose = (event: CloseEvent) => {
      if (this.ws !== ws) return;
      const duration = (Date.now() - this._connectTime) / 1000;
      log.info(
        `[onclose] code=${event.code} ` +
          `clean=${event.wasClean} duration=${duration.toFixed(1)}s ` +
          `stats: msgs=${this._msgCount} rx=${this._bytesReceived}B tx=${this._bytesSent}B`
      );
      this._notifyStatus(false);
      if (!this.intentionallyClosed && event.code !== 1000) {
        this._scheduleReconnect();
      }
    };

    ws.onerror = (event: Event) => {
      log.error("[onerror] WebSocket 错误:", event.type);
      // Browser also fires onclose
    };

    this.ws = ws;
  }

  private _scheduleReconnect(): void {
    if (this.intentionallyClosed || this.reconnectTimer) return;
    if (!this.scopeCurrent()) { this.disconnect(); this._notifyReconnectFailed(); return; }
    if (this.reconnectAttempts >= MAX_RECONNECT_ATTEMPTS) {
      log.warn("[_scheduleReconnect] 达到最大重连次数，停止重连");
      this._notifyReconnectFailed();
      return;
    }
    this.reconnectAttempts++;
    log.info(
      `[_scheduleReconnect] ${this.reconnectAttempts}/${MAX_RECONNECT_ATTEMPTS} ` +
        `延迟 ${RECONNECT_DELAY_MS}ms 后重连`
    );
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      if (!this.intentionallyClosed) this.connect();
    }, RECONNECT_DELAY_MS);
  }

  private _cleanupWs(): void {
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
      log.debug("[_cleanupWs] 重连定时器已清除");
    }
    if (this.ws) {
      const state = ["CONNECTING", "OPEN", "CLOSING", "CLOSED"][this.ws.readyState];
      log.info(`[_cleanupWs] 清理 WebSocket (state=${state})`);
      this.ws.onopen = null;
      this.ws.onmessage = null;
      this.ws.onclose = null;
      this.ws.onerror = null;
      try {
        this.ws.close();
      } catch {
        log.warn("[_cleanupWs] close 异常");
      }
      this.ws = null;
    }
  }

  disconnect(): void {
    log.info("[disconnect] 主动断开连接");
    this.intentionallyClosed = true;
    this.generation++;
    this.pending?.abort();
    this.pending = null;
    this.connecting = false;
    this._cleanupWs();
    this._notifyStatus(false);
  }

  reset(): void {
    log.info("[reset] 重置重连计数器");
    this.intentionallyClosed = false;
    this.reconnectAttempts = 0;
  }

  /**
   * Send text to the WebSocket (direct passthrough).
   */
  send(data: string): void {
    if (!this.scopeCurrent()) { this.disconnect(); return; }
    if (this.ws?.readyState === WebSocket.OPEN) {
      this._bytesSent += data.length;
      this.ws.send(data);
    } else {
      const state = this.ws ? ["CONNECTING", "OPEN", "CLOSING", "CLOSED"][this.ws.readyState] : "null";
      log.warn(`[send] 未连接 (state=${state})，丢弃数据 len=${data.length}`);
    }
  }

  /**
   * Send a resize event.
   */
  sendResize(cols: number, rows: number): void {
    log.info(`[sendResize] cols=${cols} rows=${rows}`);
    // Format: ESC[8;rows;colst
    this.send(`\x1b[8;${rows};${cols}t`);
  }

  /**
   * Send an activate message (notify backend this session is active).
   */
  sendActivate(): void {
    log.info(`[sendActivate] session=${this.sessionId}`);
    this.send(`\x1b[?9999;activateh`);
  }

  onMessage(handler: MessageHandler): () => void {
    this.messageHandlers.push(handler);
    return () => {
      this.messageHandlers = this.messageHandlers.filter((h) => h !== handler);
    };
  }

  onStatus(handler: StatusHandler): () => void {
    this.statusHandlers.push(handler);
    return () => {
      this.statusHandlers = this.statusHandlers.filter((h) => h !== handler);
    };
  }

  /** Subscribe to permanent reconnect failure (max attempts exhausted). */
  onReconnectFailed(handler: ReconnectFailedHandler): () => void {
    this.reconnectFailedHandlers.push(handler);
    return () => {
      this.reconnectFailedHandlers = this.reconnectFailedHandlers.filter((h) => h !== handler);
    };
  }

  /** Bind delayed human consent to this exact live socket, not a later
   * reconnection or another terminal's session. No credentials exposed. */
  captureSendScope(): () => boolean {
    const ws=this.ws,generation=this.generation;
    return ()=>!!ws&&ws===this.ws&&generation===this.generation&&
      ws.readyState===WebSocket.OPEN&&this.scopeCurrent();
  }

  get isConnected(): boolean {
    return this.ws?.readyState === WebSocket.OPEN;
  }

  private _notifyMessage(data: string): void {
    for (const h of this.messageHandlers) h(data);
  }

  private _notifyStatus(connected: boolean): void {
    for (const h of this.statusHandlers) h(connected);
  }

  private _notifyReconnectFailed(): void {
    for (const h of this.reconnectFailedHandlers) h();
  }
}

// Multi-instance cache keyed by session_id
const _instances: Map<string, TerminalWebSocket> = new Map();

export function getWebSocket(
  backend: TerminalBackend,
  sessionId: string = "default",
  terminalType: "local" | "ssh" = "local",
  sshConnectionId?: string
): TerminalWebSocket {
  // For SSH connections, use a distinct cache key (includes connection_id)
  const cacheKey = JSON.stringify([sessionId, backend.origin, backend.engine, terminalType, sshConnectionId]);

  if (!_instances.has(cacheKey)) {
    _instances.set(cacheKey, new TerminalWebSocket(backend, sessionId, terminalType, sshConnectionId));
  }
  return _instances.get(cacheKey)!;
}

export function closeWebSocket(sessionId: string): void {
  // Find and close all instances whose key starts with this sessionId
  for (const [key, instance] of _instances.entries()) {
    if (JSON.parse(key)[0] === sessionId) {
      instance.disconnect();
      _instances.delete(key);
    }
  }
}
