"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { getApiBaseUrl, getWsBaseUrl } from "./config";
import { chatApiOrigin, chatEngine, newChatId, rustChatUrl, type ChatEngine } from "./chatTransport";
import { getAccessKey } from "./auth";
import {sharedDelivery,type SharedTurn} from "./sharedChatDelivery.mjs";
import { useBackendEngine } from "./backendEngine";
import { legacyChatSocketUrl } from "./terminalTransport";
import axios from "./axios";
import { isAxiosError } from "axios";
import { RustToolSession, isRustToolEvent, type RustToolState, type ToolMode,
  type ToolTarget, type ExecutionScope, type AnalysisSelection } from "./rustToolProtocol";

export interface ToolCall {
  id: string;
  tool: string;
  args: Record<string, unknown>;
  status: "running" | "done";
  result?: string;
}

export type ContentBlock =
  | { type: "text"; text: string }
  | { type: "tool"; toolCall: ToolCall };

export interface ChatMessage {
  id: string;
  role: "user" | "assistant";
  content: string;
  timestamp: number;
  toolCalls?: ToolCall[];
  contentBlocks?: ContentBlock[];
  thinking?: string;  // AI reasoning trace
}

export type ChatMode = "chat" | "craft" | "ask";
export type SharedChatDestination = {provider:string; model:string; revision:string};
export type SharedChatAnswer = {id:string; text:string};

export interface ToolApproval {
  approvalId: string;
  tool: string;
  args: Record<string, unknown>;
}

export interface Conversation {
  id: string;
  title: string;
  messages: ChatMessage[];
  inputTokens: number;
  outputTokens: number;
}

export interface ChatState {
  engine: ChatEngine;
  conversations: Conversation[];
  activeConvId: string;
  messages: ChatMessage[];      // derived: active conversation messages
  isStreaming: boolean;
  isConnected: boolean;
  error: string | null;
  mode: ChatMode;
  model: string;
  inputTokens: number;          // derived: active conversation tokens
  outputTokens: number;         // derived: active conversation tokens
  maxContext: number;
  messageQueue: string[];       // pending messages queued during streaming
  pendingApproval: ToolApproval | null;  // ask mode: tool call awaiting user approval
}

type StoredConversation = {
  id: string;
  title: string;
  messages: Array<{ role: "user" | "assistant"; content: string; thinking?: string; timestamp?: number }>;
  input_tokens: number;
  output_tokens: number;
};

function restoreConversations(value: unknown): Conversation[] {
  if (!Array.isArray(value)) throw new Error("Invalid history response");
  return (value as StoredConversation[]).map((c) => ({
    id: c.id, title: c.title, messages: (c.messages || []).map((m, i) => ({
      id: c.id + "-" + i, role: m.role, content: m.content, thinking: m.thinking,
      timestamp: m.timestamp ? Math.round(m.timestamp * 1000) : Date.now(),
    })),
    inputTokens: c.input_tokens || 0, outputTokens: c.output_tokens || 0,
  }));
}

function makeConversation(id?: string): Conversation {
  return {
    id: id || Date.now().toString(),
    title: "",
    messages: [],
    inputTokens: 0,
    outputTokens: 0,
  };
}

// Helper: update a specific conversation by id and sync derived fields
function updateConv(s: ChatState, convId: string, updater: (conv: Conversation) => Conversation): ChatState {
  const conversations = s.conversations.map((c) =>
    c.id === convId ? updater(c) : c
  );
  const activeConv = conversations.find((c) => c.id === s.activeConvId);
  if (!activeConv) return { ...s, conversations };
  return {
    ...s,
    conversations,
    messages: activeConv.messages,
    inputTokens: activeConv.inputTokens,
    outputTokens: activeConv.outputTokens,
  };
}

// Helper: update active conversation and sync derived fields
function updateActiveConv(s: ChatState, updater: (conv: Conversation) => Conversation): ChatState {
  return updateConv(s, s.activeConvId, updater);
}

const initialConv = makeConversation("1");

export function useChatWs() {
  const backend = useBackendEngine();
  const [state, setState] = useState<ChatState>({
    engine: "unknown",
    conversations: [initialConv],
    activeConvId: initialConv.id,
    messages: [],
    isStreaming: false,
    isConnected: false,
    error: null,
    mode: "craft",
    model: "",
    inputTokens: 0,
    outputTokens: 0,
    maxContext: 200000,
    messageQueue: [],
    pendingApproval: null,
  });

  const [rustTool, setRustTool] = useState<RustToolState | null>(null);
  const rustSession = useRef(new RustToolSession(setRustTool));
  const rustSocketCheck = useRef<(() => void) | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const engineRef = useRef<ChatEngine>("unknown");
  const connectAttempt = useRef(0);
  const connectAbort = useRef<AbortController | null>(null);
  const connecting = useRef(false);
  const historyMutation = useRef(false);
  const currentMessageRef = useRef<string>("");
  const currentThinkingRef = useRef<string>("");
  const toolCallsRef = useRef<ToolCall[]>([]);
  const currentBlocksRef = useRef<ContentBlock[]>([]);
  const currentSegmentRef = useRef<string>("");
  const isStreamingRef = useRef(false);
  const messageQueueRef = useRef<string[]>([]);
  const activeConvIdRef = useRef<string>(initialConv.id);
  const streamingConvIdRef = useRef<string>("");
  const sharedTurn = useRef<SharedTurn | null>(null);
  const [sharedAnswer,setSharedAnswer] = useState<SharedChatAnswer|null>(null);
  const clearSharedDelivery = useCallback(() => {
    if(sharedTurn.current) sharedTurn.current.cancelled = true;
    setSharedAnswer(null);
  },[]);

  // Closing the chat socket invalidates its grants and requests cancellation.
  // It never implies a remote SSH process has definitely stopped.
  const closeRustSocket = useCallback((error: string | null) => {
    ++connectAttempt.current;
    connectAbort.current?.abort();
    connectAbort.current = null;
    connecting.current = false;
    rustSocketCheck.current = null;
    sharedTurn.current = null;
    setSharedAnswer(null);
    const ws = wsRef.current;
    wsRef.current = null;
    rustSession.current.reset();
    isStreamingRef.current = false;
    messageQueueRef.current = [];
    setState(s => ({...s, isConnected: false, isStreaming: false, pendingApproval: null,
      messageQueue: [], error}));
    ws?.close();
  }, []);

  // Verify backend identity before choosing legacy or ticket transport.
  const connect = useCallback(async () => {
    if (connecting.current || historyMutation.current || wsRef.current?.readyState === WebSocket.OPEN ||
        wsRef.current?.readyState === WebSocket.CONNECTING) return;
    rustSession.current.reset();
    rustSocketCheck.current = null;
    connecting.current = true;
    const attempt = ++connectAttempt.current;
    const abort = new AbortController();
    connectAbort.current = abort;
    const accessKey = getAccessKey();
    const current = () => connectAttempt.current === attempt && getAccessKey() === accessKey;
    setState((s) => ({ ...s, isConnected: false, error: null }));
    try {
      const origin = chatApiOrigin(window.location.href, getApiBaseUrl(), axios.defaults.baseURL || "");
      if (origin !== backend.origin) throw new Error("Workspace backend changed");
      const timeout = window.setTimeout(() => abort.abort(), 10000);
      let engine: Exclude<ChatEngine, "unknown">;
      try {
        const response = await fetch(new URL("/health", origin), {
          signal: abort.signal, cache: "no-store", credentials: "omit", redirect: "error",
        });
        if (!response.ok) throw new Error("Backend health unavailable");
        engine = chatEngine(await response.json());
      } finally {
        window.clearTimeout(timeout);
      }
      if (!current() || abort.signal.aborted) return;
      if (engine !== backend.engine) throw new Error("Workspace engine changed");
      const verifyOrigin = () => {
        if (!current() || chatApiOrigin(window.location.href, getApiBaseUrl(), axios.defaults.baseURL || "") !== origin) {
          throw new Error("Backend changed");
        }
      };
      engineRef.current = engine;
      setState((s) => ({ ...s, engine, mode: engine === "rust" ? "chat" : s.mode }));
      let wsUrl: string;
      if (engine === "rust") {
        verifyOrigin();
        const history = await axios.get("/api/chat/conversations", {signal:abort.signal});
        verifyOrigin();
        const convs = restoreConversations(history.data?.conversations);
        const restored = convs.length ? convs : [makeConversation(newChatId())];
        const active = restored[0];
        activeConvIdRef.current = active.id;
        messageQueueRef.current = [];
        isStreamingRef.current = false;
        setState((s) => ({
          ...s, conversations: restored, activeConvId: active.id, messages: active.messages,
          inputTokens: active.inputTokens, outputTokens: active.outputTokens,
          maxContext: 0, isStreaming: false, messageQueue: [], pendingApproval: null,
        }));
        const ticket = await axios.post("/api/auth/ws-ticket", {
          session_id: "chat", terminal_type: "chat",
        }, {signal:abort.signal});
        verifyOrigin();
        if (ticket.data?.expires_in_seconds !== 30) throw new Error("Invalid chat ticket lifetime");
        wsUrl = rustChatUrl(origin, ticket.data?.ticket);
      } else {
        // Explicit legacy health only; preserve the Python transport.
        wsUrl = legacyChatSocketUrl(backend, getWsBaseUrl(), accessKey);
      }
      verifyOrigin();
      if (abort.signal.aborted) return;
      const ws = new WebSocket(wsUrl);
      wsRef.current = ws;
      rustSocketCheck.current = verifyOrigin;
      const live = () => current() && wsRef.current === ws;
      ws.onopen = () => {
        if (!live()) {
          if (engine === "rust" && wsRef.current === ws) closeRustSocket("Chat identity changed");
          else ws.close();
          return;
        }
        try { verifyOrigin(); }
        catch { closeRustSocket("Chat backend changed"); return; }
        setState((s) => ({ ...s, isConnected: true, error: null }));
      };
      ws.onclose = () => {
        if (wsRef.current !== ws) return;
        if (engine === "rust") {
          closeRustSocket("Chat disconnected; reconnect to continue");
          return;
        }
        if (!live()) return;
        wsRef.current = null;
        isStreamingRef.current = false;
        messageQueueRef.current = [];
        setState((s) => ({ ...s, isConnected: false, isStreaming: false,
          messageQueue: [], pendingApproval: null }));
      };
      ws.onerror = () => {
        if (engine === "rust" && wsRef.current === ws) {
          closeRustSocket("Chat connection failed");
          return;
        }
        if (!live()) return;
        const lang = localStorage.getItem("winkterm-language");
        setState((s) => ({ ...s, error: lang === "zh" ? "连接失败" : lang === "fr" ? "Échec de la connexion" : "Connection failed" }));
      };
      ws.onmessage = (event) => {
        if (wsRef.current !== ws) return;
        if (engine === "rust") {
          try {
            verifyOrigin();
            const data = JSON.parse(event.data);
            if (isRustToolEvent(data)) {
              if (isStreamingRef.current || historyMutation.current ||
                  rustSession.current.current?.convId !== activeConvIdRef.current) {
                throw new Error("Unexpected tool response");
              }
              rustSession.current.receive(data, Date.now());
              return;
            }
            if (rustSession.current.busy) {
              if (data.type === "error" || data.type === "stopped") {
                // Do not let a generic error leave a reusable grant behind.
                closeRustSocket("Rust tool operation ended; reconnect to continue");
                return;
              }
              throw new Error("Unexpected chat response during tool operation");
            }
            handleMessage(data);
          } catch { closeRustSocket("Invalid Rust chat response or backend changed"); }
          return;
        }
        if (!live()) return;
        try { verifyOrigin(); }
        catch { closeRustSocket("Chat backend changed"); return; }
        try { handleMessage(JSON.parse(event.data)); }
        catch { setState((s) => ({ ...s, error: "Invalid chat response" })); }
      };
    } catch {
      if (current()) setState((s) => ({ ...s, isConnected: false,
        error: "Chat connection unavailable; check backend and AI configuration" }));
    } finally {
      if (connectAttempt.current === attempt) {
        connecting.current = false;
        connectAbort.current = null;
      }
    }
  // handleMessage is a stable callback using refs.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [backend, closeRustSocket]);

  // Handle incoming messages
  const handleMessage = useCallback((data: {
    type: string;
    content?: string;
    message?: string;
    mode?: string;
    model?: string;
    tool?: string;
    args?: Record<string, unknown>;
    result?: string;
    input_tokens?: number;
    output_tokens?: number;
    max_context?: number;
    conv_id?: string;
    title?: string;
    approval_id?: string;
  }) => {
    const delivery=sharedDelivery(engineRef.current==="rust"?sharedTurn.current:null,data,activeConvIdRef.current);
    if(delivery){
      if(delivery.ended){
        if(delivery.answer)setSharedAnswer(delivery.answer);
        sharedTurn.current=null;
        isStreamingRef.current=false;
        setState(s=>({...s,isStreaming:false,pendingApproval:null,error:data.type==="error"?(data.message||"Shared Chat error"):null}));
      }
      return;
    }
    if (engineRef.current === "rust" &&
        (data.type === "thinking" || data.type === "token" || data.type === "end")) {
      const convId = streamingConvIdRef.current;
      if (data.type === "thinking") currentThinkingRef.current += data.content || "";
      if (data.type === "token") currentMessageRef.current += data.content || "";
      if (data.type === "end") {
        currentMessageRef.current = data.content ?? currentMessageRef.current;
        isStreamingRef.current = false;
      }
      const content = currentMessageRef.current;
      const thinking = currentThinkingRef.current;
      const ended = data.type === "end";
      const timestamp = Date.now();
      const message: ChatMessage = {
        id: newChatId(), role: "assistant", content, timestamp,
        thinking: thinking || undefined,
      };
      setState((s) => {
        const updated = updateConv(s, convId, (conv) => {
          const messages = [...conv.messages];
          const last = messages[messages.length - 1];
          if (last?.role === "assistant") {
            messages[messages.length - 1] = {
              ...last, content, thinking: thinking || undefined, contentBlocks: undefined,
            };
          } else {
            messages.push(message);
          }
          return { ...conv, messages };
        });
        return ended ? { ...updated, isStreaming: false, pendingApproval: null } : updated;
      });
      return;
    }
    switch (data.type) {
      case "start":
        currentMessageRef.current = "";
        currentThinkingRef.current = "";
        toolCallsRef.current = [];
        currentBlocksRef.current = [];
        currentSegmentRef.current = "";
        isStreamingRef.current = true;
        // Resume: this WS never sent chat but server pushes start (in-flight stream takeover).
        // Use conv_id from start so subsequent tokens land on the correct conversation.
        if (data.conv_id) {
          streamingConvIdRef.current = data.conv_id;
        }
        setState((s) => ({ ...s, isStreaming: true }));
        break;

      case "thinking":
        if (data.content) {
          currentThinkingRef.current += data.content;
          setState((s) =>
            updateConv(s, streamingConvIdRef.current, (conv) => {
              const messages = [...conv.messages];
              const lastMsg = messages[messages.length - 1];
              if (lastMsg?.role === "assistant") {
                messages[messages.length - 1] = {
                  ...lastMsg,
                  content: currentMessageRef.current,
                  thinking: currentThinkingRef.current,
                  toolCalls: toolCallsRef.current.length > 0 ? [...toolCallsRef.current] : undefined,
                };
              } else {
                messages.push({
                  id: Date.now().toString(),
                  role: "assistant",
                  content: currentMessageRef.current,
                  thinking: currentThinkingRef.current,
                  timestamp: Date.now(),
                  toolCalls: toolCallsRef.current.length > 0 ? [...toolCallsRef.current] : undefined,
                });
              }
              return { ...conv, messages };
            })
          );
        }
        break;

      case "token":
        if (data.content) {
          currentMessageRef.current += data.content;
          currentSegmentRef.current += data.content;
          const tokenBlocks: ContentBlock[] = [
            ...currentBlocksRef.current,
            { type: "text", text: currentSegmentRef.current },
          ];
          setState((s) =>
            updateConv(s, streamingConvIdRef.current, (conv) => {
              const messages = [...conv.messages];
              const lastMsg = messages[messages.length - 1];
              if (lastMsg?.role === "assistant") {
                messages[messages.length - 1] = {
                  ...lastMsg,
                  content: currentMessageRef.current,
                  thinking: currentThinkingRef.current || undefined,
                  contentBlocks: tokenBlocks,
                  toolCalls: toolCallsRef.current.length > 0 ? [...toolCallsRef.current] : undefined,
                };
              } else {
                messages.push({
                  id: Date.now().toString(),
                  role: "assistant",
                  content: currentMessageRef.current,
                  thinking: currentThinkingRef.current || undefined,
                  timestamp: Date.now(),
                  contentBlocks: tokenBlocks,
                  toolCalls: toolCallsRef.current.length > 0 ? [...toolCallsRef.current] : undefined,
                });
              }
              return { ...conv, messages };
            })
          );
        }
        break;

      case "tool_start":
        if (data.tool) {
          // Finalize current text segment before tool
          if (currentSegmentRef.current) {
            currentBlocksRef.current = [
              ...currentBlocksRef.current,
              { type: "text", text: currentSegmentRef.current },
            ];
            currentSegmentRef.current = "";
          }
          const newToolCall: ToolCall = {
            id: `${Date.now()}-${data.tool}-${Math.random().toString(36).slice(2, 10)}`,
            tool: data.tool,
            args: data.args || {},
            status: "running",
          };
          toolCallsRef.current = [...toolCallsRef.current, newToolCall];
          currentBlocksRef.current = [
            ...currentBlocksRef.current,
            { type: "tool", toolCall: newToolCall },
          ];
          const toolStartBlocks: ContentBlock[] = [...currentBlocksRef.current];
          setState((s) =>
            updateConv(s, streamingConvIdRef.current, (conv) => {
              const messages = [...conv.messages];
              const lastMsg = messages[messages.length - 1];
              if (lastMsg?.role === "assistant") {
                messages[messages.length - 1] = {
                  ...lastMsg,
                  content: currentMessageRef.current,
                  contentBlocks: toolStartBlocks,
                  toolCalls: [...toolCallsRef.current],
                };
              }
              return { ...conv, messages };
            })
          );
        }
        break;

      case "tool_end":
        if (data.tool) {
          toolCallsRef.current = toolCallsRef.current.map((tc) =>
            tc.tool === data.tool
              ? { ...tc, status: "done" as const, result: data.result }
              : tc
          );
          let toolEndUpdated = false;
          currentBlocksRef.current = currentBlocksRef.current.map((block) => {
            if (!toolEndUpdated && block.type === "tool" && block.toolCall.tool === data.tool && block.toolCall.status === "running") {
              toolEndUpdated = true;
              return { type: "tool" as const, toolCall: { ...block.toolCall, status: "done" as const, result: data.result } };
            }
            return block;
          });
          const toolEndBlocks: ContentBlock[] = [...currentBlocksRef.current];
          setState((s) =>
            updateConv(s, streamingConvIdRef.current, (conv) => {
              const messages = [...conv.messages];
              const lastMsg = messages[messages.length - 1];
              if (lastMsg?.role === "assistant") {
                messages[messages.length - 1] = {
                  ...lastMsg,
                  contentBlocks: toolEndBlocks,
                  toolCalls: [...toolCallsRef.current],
                };
              }
              return { ...conv, messages };
            })
          );
        }
        break;

      case "tool_approval":
        // ask mode: backend paused before executing a tool, waiting for the user
        if (data.approval_id && data.tool) {
          const approval: ToolApproval = {
            approvalId: data.approval_id,
            tool: data.tool,
            args: data.args || {},
          };
          setState((s) => ({ ...s, pendingApproval: approval }));
        }
        break;

      case "conversation_title":
        if (engineRef.current === "rust" && typeof data.conv_id === "string" && typeof data.title === "string") {
          const id = data.conv_id;
          const title = data.title;
          setState((s) => updateConv(s, id, (conv) => ({ ...conv, title })));
        }
        break;

      case "end":
        isStreamingRef.current = false;
        setState((s) => {
          const updated = updateConv(s, streamingConvIdRef.current, (conv) => {
            const messages = [...conv.messages];
            const lastMsg = messages[messages.length - 1];
            if (lastMsg?.role === "assistant" && data.content) {
              messages[messages.length - 1] = { ...lastMsg, content: data.content };
            }
            return { ...conv, messages };
          });
          return { ...updated, isStreaming: false, pendingApproval: null };
        });
        break;

      case "error":
        isStreamingRef.current = false;
        setState((s) => ({ ...s, error: data.message || "Unknown error", isStreaming: false, pendingApproval: null }));
        break;

      case "stopped":
        isStreamingRef.current = false;
        setState((s) => ({ ...s, isStreaming: false, pendingApproval: null }));
        break;

      case "mode_changed":
        if (data.mode === "chat" || data.mode === "craft" || data.mode === "ask") {
          setState((s) => ({ ...s, mode: data.mode as ChatMode }));
        }
        break;

      case "model_changed":
        if (data.model) {
          setState((s) => ({ ...s, model: data.model as string }));
        }
        break;

      case "usage":
        if (typeof data.input_tokens === "number" && typeof data.output_tokens === "number") {
          const targetId = data.conv_id || streamingConvIdRef.current;
          setState((s) => {
            const updated = targetId
              ? updateConv(s, targetId, (conv) => ({
                  ...conv,
                  inputTokens: data.input_tokens as number,
                  outputTokens: data.output_tokens as number,
                }))
              : s;
            return {
              ...updated,
              maxContext: (data.max_context as number) || s.maxContext,
            };
          });
        }
        break;
    }
  }, []);

  // Send immediately (does not check streaming state)
  const rawSend = useCallback((content: string) => {
    if (!wsRef.current || wsRef.current.readyState !== WebSocket.OPEN) return;

    try {
      if (!rustSocketCheck.current) throw new Error("Missing socket identity");
      rustSocketCheck.current();
    } catch { closeRustSocket("Chat backend changed"); return; }
    if (engineRef.current === "rust") {
      if (isStreamingRef.current || historyMutation.current || rustSession.current.busy) return;
      rustSession.current.reset();
      if (!content.trim() || new TextEncoder().encode(content).length > 32768) {
        setState((s) => ({ ...s, error: "Message exceeds the 32 KiB chat limit" }));
        return;
      }
      isStreamingRef.current = true;
      setState((s) => ({ ...s, isStreaming: true }));
    }

    // Bind this stream to the initiating conversation to avoid cross-talk after new/switch
    const convId = activeConvIdRef.current;
    streamingConvIdRef.current = convId;

    const userMsg: ChatMessage = {
      id: engineRef.current === "rust" ? newChatId() : Date.now().toString(),
      role: "user",
      content,
      timestamp: Date.now(),
    };

    setState((s) =>
      updateConv(s, convId, (conv) => ({
        ...conv,
        messages: [...conv.messages, userMsg],
      }))
    );
    setState((s) => ({ ...s, error: null }));

    try {
      wsRef.current.send(JSON.stringify({ type: "chat", content, conv_id: convId }));
    } catch {
      isStreamingRef.current = false;
      setState((s) => ({ ...s, isStreaming: false, error: "Chat send failed" }));
    }
  }, [closeRustSocket]);

  const sendSharedMessage = useCallback((content:string,id:string,expected:SharedChatDestination):boolean=>{
    const ws=wsRef.current;
    if(engineRef.current!=="rust"||!ws||ws.readyState!==WebSocket.OPEN||
        isStreamingRef.current||historyMutation.current||rustSession.current.busy||sharedTurn.current||
        !content.trim()||new TextEncoder().encode(content).length>8192||!id||
        !expected.provider||!expected.model||!expected.revision) return false;
    try{if(!rustSocketCheck.current) throw new Error("Missing socket identity");rustSocketCheck.current();}
    catch{closeRustSocket("Chat backend changed");return false;}
    const conv=activeConvIdRef.current;
    rustSession.current.reset();
    sharedTurn.current={id,conv,started:false,cancelled:false};
    setSharedAnswer(null);
    streamingConvIdRef.current=conv;
    isStreamingRef.current=true;
    setState(s=>({...s,isStreaming:true,error:null}));
    try{ws.send(JSON.stringify({type:"chat",conv_id:conv,content,expected}));return true;}
    catch{sharedTurn.current=null;isStreamingRef.current=false;setState(s=>({...s,isStreaming:false,error:"Shared Chat send failed"}));return false;}
  },[closeRustSocket]);

  // Send message: queue if streaming, otherwise send directly
  const sendMessage = useCallback((content: string) => {
    if (!wsRef.current || wsRef.current.readyState !== WebSocket.OPEN) {
      const lang = localStorage.getItem("winkterm-language");
      setState((s) => ({ ...s, error: lang === "zh" ? "未连接" : lang === "fr" ? "Non connecté" : "Not connected" }));
      return;
    }

    if (engineRef.current === "rust" && rustSession.current.busy) return;
    if (isStreamingRef.current) {
      if (engineRef.current === "rust") return;
      const next = [...messageQueueRef.current, content];
      messageQueueRef.current = next;
      setState((s) => ({ ...s, messageQueue: next }));
      return;
    }

    rawSend(content);
  }, [rawSend]);

  // Auto-send first queued message when streaming ends
  useEffect(() => {
    if (engineRef.current !== "rust" && !state.isStreaming && messageQueueRef.current.length > 0) {
      const [next, ...rest] = messageQueueRef.current;
      messageQueueRef.current = rest;
      setState((s) => ({ ...s, messageQueue: rest }));
      rawSend(next);
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state.isStreaming]);

  // Interrupt generation and send the given message (it takes priority over other queued items)
  const interruptAndSend = useCallback((content: string) => {
    if (engineRef.current === "rust") return;
    messageQueueRef.current = [content];
    setState((s) => ({ ...s, messageQueue: [content] }));
    if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
      try {
  if (!rustSocketCheck.current) throw new Error("Missing socket identity");
  rustSocketCheck.current();
} catch { wsRef.current?.close(); return; }

      wsRef.current.send(JSON.stringify({ type: "stop" }));
    }
  }, []);

  // Remove message at the given queue index
  const removeFromQueue = useCallback((index: number) => {
    const next = messageQueueRef.current.filter((_, i) => i !== index);
    messageQueueRef.current = next;
    setState((s) => ({ ...s, messageQueue: next }));
  }, []);

  // Create a new conversation
  const newConversation = useCallback(() => {
    if (engineRef.current === "unknown" || (engineRef.current === "rust" && (isStreamingRef.current || historyMutation.current || connecting.current || rustSession.current.busy))) return;
    if (engineRef.current === "rust") {
      if (state.conversations.length >= 16) {
        setState(s => ({...s, error: "Conversation limit reached; delete a conversation first"}));
        return;
      }
      rustSession.current.reset();
    }
    messageQueueRef.current = [];
    isStreamingRef.current = false;
    const conv = makeConversation(engineRef.current === "rust" ? newChatId() : undefined);
    if (engineRef.current === "rust") activeConvIdRef.current = conv.id;
    setState((s) => {
      if (engineRef.current === "rust" && s.conversations.length >= 16) {
        activeConvIdRef.current = s.activeConvId;
        return { ...s, error: "Conversation limit reached; delete a conversation first" };
      }
      activeConvIdRef.current = conv.id;
      return ({
      ...s,
      conversations: [...s.conversations, conv],
      activeConvId: conv.id,
      messages: [],
      inputTokens: 0,
      outputTokens: 0,
      isStreaming: false,
      messageQueue: [],
      error: null,
    });
    });
  }, [state.conversations.length]);

  // Switch active conversation
  const switchConversation = useCallback((id: string) => {
    if (engineRef.current === "rust") {
      if (isStreamingRef.current || historyMutation.current || connecting.current || rustSession.current.busy ||
          !state.conversations.some(c => c.id === id)) return;
      if (activeConvIdRef.current !== id) rustSession.current.reset();
      activeConvIdRef.current = id;
    }
    messageQueueRef.current = [];
    setState((s) => {
      const conv = s.conversations.find((c) => c.id === id);
      if (!conv || conv.id === s.activeConvId) return s;
      activeConvIdRef.current = id;
      return {
        ...s,
        activeConvId: id,
        messages: conv.messages,
        inputTokens: conv.inputTokens,
        outputTokens: conv.outputTokens,
        messageQueue: [],
        error: null,
      };
    });
  }, [state.conversations]);

  // Delete conversation
  const deleteConversation = useCallback(async (id: string) => {
    if (engineRef.current === "unknown") return;
    if (engineRef.current === "rust") {
      if (isStreamingRef.current || historyMutation.current || connecting.current || rustSession.current.busy) return;
      rustSession.current.reset();
      historyMutation.current = true;
      const attempt = connectAttempt.current;
      const key = getAccessKey();
      try {
        chatApiOrigin(window.location.href, getApiBaseUrl(), axios.defaults.baseURL || "");
        await axios.delete("/api/chat/conversations/" + encodeURIComponent(id));
        if (attempt !== connectAttempt.current || key !== getAccessKey()) return;
        setState((s) => {
          const remaining = s.conversations.filter((c) => c.id !== id);
          const conversations = remaining.length ? remaining : [makeConversation(newChatId())];
          const active = conversations.find((c) => c.id === s.activeConvId) || conversations[0];
          activeConvIdRef.current = active.id;
          return { ...s, conversations, activeConvId: active.id, messages: active.messages,
            inputTokens: active.inputTokens, outputTokens: active.outputTokens, error: null };
        });
      } catch {
        if (attempt === connectAttempt.current) setState((s) => ({ ...s, error: "Cannot delete conversation" }));
      } finally { historyMutation.current = false; }
      return;
    }
    if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
      try {
  if (!rustSocketCheck.current) throw new Error("Missing socket identity");
  rustSocketCheck.current();
} catch { wsRef.current?.close(); return; }

      wsRef.current.send(JSON.stringify({ type: "delete_conv", conv_id: id }));
    }
    setState((s) => {
      if (s.conversations.length <= 1) return s;
      const conversations = s.conversations.filter((c) => c.id !== id);
      let activeConvId = s.activeConvId;
      if (activeConvId === id) {
        const deletedIndex = s.conversations.findIndex((c) => c.id === id);
        const newIndex = Math.max(0, deletedIndex - 1);
        activeConvId = conversations[newIndex].id;
      }
      const activeConv = conversations.find((c) => c.id === activeConvId)!;
      return {
        ...s,
        conversations,
        activeConvId,
        messages: activeConv.messages,
        inputTokens: activeConv.inputTokens,
        outputTokens: activeConv.outputTokens,
        isStreaming: s.activeConvId === id ? false : s.isStreaming,
      };
    });
  }, []);

  // Switch mode
  const switchMode = useCallback((mode: ChatMode) => {
    if (engineRef.current !== "python") return;
    if (!wsRef.current || wsRef.current.readyState !== WebSocket.OPEN) {
      const lang = localStorage.getItem("winkterm-language");
      setState((s) => ({ ...s, error: lang === "zh" ? "未连接" : lang === "fr" ? "Non connecté" : "Not connected" }));
      return;
    }
    try {
  if (!rustSocketCheck.current) throw new Error("Missing socket identity");
  rustSocketCheck.current();
} catch { wsRef.current?.close(); return; }

    wsRef.current.send(JSON.stringify({ type: "switch_mode", mode }));
  }, []);

  // Switch model
  const switchModel = useCallback((model: string) => {
    if (engineRef.current !== "python") return;
    if (!wsRef.current || wsRef.current.readyState !== WebSocket.OPEN) {
      const lang = localStorage.getItem("winkterm-language");
      setState((s) => ({ ...s, error: lang === "zh" ? "未连接" : lang === "fr" ? "Non connecté" : "Not connected" }));
      return;
    }
    try {
  if (!rustSocketCheck.current) throw new Error("Missing socket identity");
  rustSocketCheck.current();
} catch { wsRef.current?.close(); return; }

    wsRef.current.send(JSON.stringify({ type: "switch_model", model }));
    setState((s) => ({ ...s, model }));
  }, []);

  // A conflict is never retried automatically. Refresh only the title, not
  // the message context, and discard responses from an invalidated identity.
  const recoverTitleConflict = useCallback(async (id: string, guard: () => void) => {
    const message = "Conversation title changed elsewhere. Your edit was not saved.";
    try {
      guard();
      const response = await axios.get("/api/chat/conversations/" + encodeURIComponent(id), { timeout: 10000 });
      guard();
      const current = response.data?.conversation;
      if (current?.id !== id || typeof current.title !== "string" ||
          new TextEncoder().encode(current.title).length > 256) throw new Error("Invalid conversation");
      setState(s => ({ ...updateConv(s, id, c => ({ ...c, title: current.title })), error: message }));
    } catch {
      try {
        guard();
        setState(s => ({ ...s, error: message + " Reconnect to refresh." }));
      } catch { /* Scope changed; discard the result. */ }
    }
  }, []);

  // Suggestion is read-only until the caller explicitly accepts a title.
  const suggestConvTitle = useCallback(async (id: string, expectedTitle: string, confirmTitle: (title: string) => string | null | Promise<string | null>) => {
    if (engineRef.current !== "rust" || historyMutation.current || isStreamingRef.current ||
        connecting.current || rustSession.current.busy || activeConvIdRef.current !== id) return;
    historyMutation.current = true;
    const attempt = connectAttempt.current;
    const key = getAccessKey();
    const origin = axios.defaults.baseURL || "";
    const guard = () => {
      if (attempt !== connectAttempt.current || key !== getAccessKey() ||
          engineRef.current !== "rust" || activeConvIdRef.current !== id ||
          origin !== (axios.defaults.baseURL || "")) throw new Error("Conversation identity changed");
      chatApiOrigin(window.location.href, getApiBaseUrl(), origin);
      if (!rustSocketCheck.current) throw new Error("Missing socket identity");
      rustSocketCheck.current();
    };
    try {
      guard();
      const path = "/api/chat/conversations/" + encodeURIComponent(id);
      const response = await axios.post(path + "/suggest-title", { consent: true }, { timeout: 30000 });
      guard();
      const suggestion = response.data?.title;
      if (typeof suggestion !== "string" || !suggestion.trim() ||
          new TextEncoder().encode(suggestion).length > 256 || /[\u0000-\u001f\u007f-\u009f]/.test(suggestion))
        throw new Error("Invalid title suggestion");
      const chosen = await confirmTitle(suggestion);
      if (chosen === null) return;
      const title = chosen.trim();
      if (!title || new TextEncoder().encode(title).length > 256 ||
          /[\u0000-\u001f\u007f-\u009f]/.test(title)) throw new Error("Invalid conversation title");
      guard();
      await axios.post(path + "/title", { title, expected_title: expectedTitle }, { timeout: 10000 });
      guard();
      setState(s => ({ ...updateConv(s, id, c => ({ ...c, title })), error: null }));
    } catch (error) {
      if (isAxiosError(error) && error.response?.status === 409) {
        await recoverTitleConflict(id, guard);
      } else if (attempt === connectAttempt.current && key === getAccessKey())
        setState(s => ({ ...s, error: "Cannot generate or save conversation title" }));
    } finally { historyMutation.current = false; }
  }, [recoverTitleConflict]);

  // Update conversation title
  const updateConvTitle = useCallback(async (id: string, title: string, expectedTitle?: string) => {
    if (engineRef.current === "unknown") return;
    if (engineRef.current === "rust") {
      if (historyMutation.current || isStreamingRef.current || connecting.current || rustSession.current.busy) return;
      rustSession.current.reset();
      if (new TextEncoder().encode(title).length > 256) {
        setState((s) => ({ ...s, error: "Invalid conversation title" }));
        return;
      }
      historyMutation.current = true;
      const attempt = connectAttempt.current;
      const key = getAccessKey();
      const origin = axios.defaults.baseURL || "";
      const guard = () => {
        if (attempt !== connectAttempt.current || key !== getAccessKey() ||
            engineRef.current !== "rust" || origin !== (axios.defaults.baseURL || ""))
          throw new Error("Conversation identity changed");
        chatApiOrigin(window.location.href, getApiBaseUrl(), origin);
        if (!rustSocketCheck.current) throw new Error("Missing socket identity");
        rustSocketCheck.current();
      };
      try {
        guard();
        if (expectedTitle === undefined) throw new Error("Missing original title");
        await axios.post("/api/chat/conversations/" + encodeURIComponent(id) + "/title", { title, expected_title: expectedTitle });
        guard();
        setState(s => ({ ...updateConv(s, id, c => ({ ...c, title: title.trim() })), error: null }));
      } catch (error) {
        if (isAxiosError(error) && error.response?.status === 409) {
          await recoverTitleConflict(id, guard);
        } else {
          try { guard(); setState(s => ({ ...s, error: "Cannot rename conversation" })); }
          catch { /* Scope changed; discard the result. */ }
        }
      } finally { historyMutation.current = false; }
      return;
    }
    setState((s) => {
      const conversations = s.conversations.map((c) =>
        c.id === id ? { ...c, title } : c
      );
      const activeConv = conversations.find((c) => c.id === s.activeConvId)!;
      return {
        ...s,
        conversations,
        messages: activeConv.messages,
        inputTokens: activeConv.inputTokens,
        outputTokens: activeConv.outputTokens,
      };
    });
    // Persist to backend
    axios.post(`/api/chat/conversations/${encodeURIComponent(id)}/title`, { title })
      .catch(() => {});
  }, [recoverTitleConflict]);

  // Rust tool requests use the same authenticated socket but never chat history.
  const runRustTool = useCallback((action: (session: RustToolSession,
    send: (request: Record<string, unknown>) => void) => void) => {
    const ws = wsRef.current;
    if (engineRef.current !== "rust" || !ws || ws.readyState !== WebSocket.OPEN ||
        isStreamingRef.current || historyMutation.current || connecting.current) return false;
    try {
      if (!rustSocketCheck.current) throw new Error("Missing socket identity");
      rustSocketCheck.current();
    } catch { closeRustSocket("Chat backend changed"); return false; }
    try {
      action(rustSession.current, request => {
        try { ws.send(JSON.stringify(request)); }
        catch { closeRustSocket("Rust tool send failed"); throw new Error("Rust tool send failed"); }
      });
      setState(s => ({...s, error: null}));
      return true;
    } catch (error) {
      setState(s => ({...s, error: error instanceof Error ? error.message : "Invalid Rust tool request"}));
      return false;
    }
  }, [closeRustSocket]);

  const previewRustTool = useCallback((mode: ToolMode, content: string,
    target: ToolTarget | null, scope: ExecutionScope) => runRustTool((session, send) =>
    session.start(mode, activeConvIdRef.current, content, target, scope, send)), [runRustTool]);
  const decideRustTool = useCallback((id: string, approved: boolean) => runRustTool((session, send) => {
    if (session.current?.convId !== activeConvIdRef.current) throw new Error("Tool conversation changed");
    session.decide(id, approved, Date.now(), send);
  }), [runRustTool]);
  const analyzeRustTool = useCallback((id: string, selection: AnalysisSelection) => runRustTool((session, send) => {
    if (session.current?.convId !== activeConvIdRef.current) throw new Error("Tool conversation changed");
    session.analyze(id, selection, Date.now(), send);
  }), [runRustTool]);
  const clearRustTool = useCallback(() => {
    if (!rustSession.current.busy) rustSession.current.reset();
  }, []);
  const cancelRustTool = useCallback(() => {
    if (rustSession.current.busy) {
      // Disconnect instead of allowing a late cancellation frame to affect a new
      // request. The user can reconnect explicitly; grants cannot cross sockets.
      closeRustSocket("Cancellation requested; reconnect to continue");
    } else rustSession.current.reset();
  }, [closeRustSocket]);

  // Stop generation
  const stopGeneration = useCallback(() => {
    clearSharedDelivery();
    if(sharedTurn.current){
      closeRustSocket("Shared Chat stopped; reconnect to continue");
      return;
    }
    if (engineRef.current === "rust" && rustSession.current.busy) {
      cancelRustTool();
      return;
    }
    if (engineRef.current === "rust") rustSession.current.reset();
    if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
      try {
  if (!rustSocketCheck.current) throw new Error("Missing socket identity");
  rustSocketCheck.current();
} catch { wsRef.current?.close(); return; }

      wsRef.current.send(JSON.stringify({ type: "stop" }));
    }
  }, [cancelRustTool,clearSharedDelivery,closeRustSocket]);

  // ask mode: approve or deny the pending tool call
  const sendToolDecision = useCallback((approvalId: string, approved: boolean) => {
    if (engineRef.current !== "python") return;
    if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
      try {
  if (!rustSocketCheck.current) throw new Error("Missing socket identity");
  rustSocketCheck.current();
} catch { wsRef.current?.close(); return; }

      wsRef.current.send(JSON.stringify({ type: "tool_decision", approval_id: approvalId, approved }));
    }
    setState((s) => ({ ...s, pendingApproval: null }));
  }, []);

  // Sync active conversation id to ref
  useEffect(() => {
    activeConvIdRef.current = state.activeConvId;
  }, [state.activeConvId]);

  // Auto-connect on mount
  useEffect(() => {
    connect();
    return () => {
      ++connectAttempt.current;
      connectAbort.current?.abort();
      connectAbort.current = null;
      connecting.current = false;
      rustSession.current.reset();
      rustSocketCheck.current = null;
      const ws = wsRef.current;
      wsRef.current = null;
      ws?.close();
    };
  }, [connect]);

  // On mount, load conversation history from backend chat_store (restore after page refresh)
  useEffect(() => {
    if (state.engine !== "python") return;
    let cancelled = false;
    axios.get("/api/chat/conversations")
      .then((res) => {
        if (cancelled) return;
        const list = res.data?.conversations as Array<{
          id: string;
          title: string;
          messages: Array<{ role: "user" | "assistant"; content: string; thinking?: string; timestamp?: number }>;
          input_tokens: number;
          output_tokens: number;
        }> | undefined;
        if (!list || list.length === 0) return;
        const convs: Conversation[] = list.map((c) => ({
          id: c.id,
          title: c.title,
          messages: (c.messages || []).map((m, i) => ({
            id: `${c.id}-${i}`,
            role: m.role,
            content: m.content,
            thinking: m.thinking,
            timestamp: m.timestamp ? Math.round(m.timestamp * 1000) : Date.now(),
          })),
          inputTokens: c.input_tokens || 0,
          outputTokens: c.output_tokens || 0,
        }));
        setState((s) => {
          // Replace initial empty conversation with backend history; keep WS/connection state
          const activeConv = convs[0];
          activeConvIdRef.current = activeConv.id;
          return {
            ...s,
            conversations: convs,
            activeConvId: activeConv.id,
            messages: activeConv.messages,
            inputTokens: activeConv.inputTokens,
            outputTokens: activeConv.outputTokens,
          };
        });
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [state.engine]);

  return {
    ...state,
    rustTool,
    rustToolBusy: !!rustTool && !["completed", "finished"].includes(rustTool.phase),
    previewRustTool,
    decideRustTool,
    analyzeRustTool,
    clearRustTool,
    cancelRustTool,
    sendMessage,
    sendSharedMessage,
    sharedAnswer,
    clearSharedDelivery,
    stopGeneration,
    sendToolDecision,
    interruptAndSend,
    removeFromQueue,
    newConversation,
    switchConversation,
    deleteConversation,
    updateConvTitle,
    suggestConvTitle,
    switchMode,
    switchModel,
    reconnect: connect,
  };
}
