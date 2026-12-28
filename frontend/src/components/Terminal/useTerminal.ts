import {nativeCliTerminal} from "@/lib/nativeCliTerminal.mjs";
import {register} from "@/lib/sharedPty";
import {useAppDialog} from "@/lib/appConfirmation";
import { useEffect, useRef, useCallback, useState } from "react";
import type { Terminal } from "@xterm/xterm";
import type { FitAddon } from "@xterm/addon-fit";
import type { SerializeAddon } from "@xterm/addon-serialize";
import { TerminalWebSocket } from "@/lib/websocket";
import { useBackendEngine } from "@/lib/backendEngine";
import { terminalLink } from "@/lib/terminalTransport";
import { xtermDarkTheme, xtermLightTheme } from "@/lib/theme";
import { useI18n } from "@/lib/i18n";
import { useToast } from "@/lib/toast";
import axios from "@/lib/axios";
import { defaultAppearance, fonts, readAppearance, useRustAppearance } from "@/lib/rustTerminalPreferences";

const DEBUG = process.env.NODE_ENV === "development";
const SCREEN_SYNC_DELAY = 200; // Debounce delay (ms)

const DESKTOP_FONT_SIZE = 14;
const MOBILE_FONT_SIZE = 11;
const DESKTOP_LINE_HEIGHT = 1.4;
const MOBILE_LINE_HEIGHT = 1.15;

function getTerminalFontSettings(isCompact: boolean) {
  const mobile =
    isCompact ||
    (typeof window !== "undefined" && window.matchMedia("(max-width: 768px)").matches);
  return {
    fontSize: mobile ? MOBILE_FONT_SIZE : DESKTOP_FONT_SIZE,
    lineHeight: mobile ? MOBILE_LINE_HEIGHT : DESKTOP_LINE_HEIGHT,
  };
}

// Expose only numeric xterm buffer diagnostics in the dedicated browser E2E
// build. Never expose terminal text, commands, or clipboard contents.
function syncE2ETerminalDiagnostics(term: Terminal) {
  if (process.env.NEXT_PUBLIC_WINKTERM_E2E !== "1" || !term.element) return;
  const buffer = term.buffer.active;
  term.element.dataset.winktermScrollback = String(term.options.scrollback);
  term.element.dataset.winktermBufferLength = String(buffer.length);
  term.element.dataset.winktermBufferBaseY = String(buffer.baseY);
}

/** Sync write to clipboard within user gesture (keydown); async clipboard API failures are silently caught */
function syncCopyText(text: string): boolean {
  const el = document.createElement("textarea");
  el.value = text;
  el.setAttribute("readonly", "");
  el.style.cssText = "position:fixed;left:-9999px;opacity:0";
  document.body.appendChild(el);
  el.select();
  el.setSelectionRange(0, text.length);
  let ok = false;
  try {
    ok = document.execCommand("copy");
  } finally {
    document.body.removeChild(el);
  }
  return ok;
}

export function useTerminal(
  containerRef: React.RefObject<HTMLDivElement | null>,
  sessionId: string = "default",
  isActive: boolean = true,
  terminalType: "local" | "ssh" = "local",
  sshConnectionId?: string,
  resolvedTheme: "dark" | "light" = "dark",
  isCompact: boolean = false
) {
  const termRef = useRef<Terminal | null>(null);
  const fitAddonRef = useRef<FitAddon | null>(null);
  const serializeAddonRef = useRef<SerializeAddon | null>(null);
  const backend = useBackendEngine();
  const appearance = useRustAppearance(backend.engine === "rust");
  // The mounted terminal owns its socket; no cross-workspace cache reuse.
  const [socket] = useState(() => new TerminalWebSocket(backend, sessionId, terminalType, sshConnectionId));
  const activeRef=useRef(isActive);activeRef.current=isActive;
  const presentationRef=useRef<ReturnType<typeof nativeCliTerminal.register>|null>(null);
  const projectedRef=useRef(false);
  const sharedRef=useRef<ReturnType<typeof register>|null>(null);
  const wsRef = useRef(socket);
  const initRef = useRef(false);
  const selectionCleanupRef = useRef<(() => void) | null>(null);
  const screenSyncTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  // i18n + toast for connection-failure notifications.
  const { t,locale } = useI18n();
  const {confirm}=useAppDialog(locale);
  const translateRef = useRef(t);
  useEffect(() => { translateRef.current = t; }, [t]);
  const confirmRef=useRef(confirm);
  useEffect(()=>{confirmRef.current=confirm;},[confirm]);
  const toast = useToast();
  // Store cleanup functions
  const unsubRef = useRef<{ msg?: () => void; status?: () => void; reconnectFailed?: () => void }>({});

  const init = useCallback(async () => {
    if (initRef.current) return;
    if (!containerRef.current) return;

    // Check container has valid dimensions
    if (containerRef.current.offsetWidth === 0 || containerRef.current.offsetHeight === 0) {
      DEBUG && console.log(`[useTerminal] 容器尺寸为 0，跳过初始化, sessionId=${sessionId}`);
      initRef.current = false; // Allow retry later
      return;
    }

    initRef.current = true;
    DEBUG && console.log(`[useTerminal] 开始初始化, sessionId=${sessionId}, type=${terminalType}`);

    // Dynamic import
    const { Terminal } = await import("@xterm/xterm");
    const { FitAddon } = await import("@xterm/addon-fit");
    const { WebLinksAddon } = await import("@xterm/addon-web-links");
    const { SerializeAddon } = await import("@xterm/addon-serialize");

    // During import the container may have been hidden (display:none) by the parent
    // (SplitContainer), e.g. when the agent creates multiple terminals and an intermediate
    // tab is briefly activated then deactivated. Continuing init would open xterm + fit
    // on a zero-dim container, yielding abnormally small xterm.cols. Bail out and let
    // ResizeObserver retry init when the container becomes visible again.
    if (
      !containerRef.current ||
      containerRef.current.offsetWidth === 0 ||
      containerRef.current.offsetHeight === 0
    ) {
      DEBUG && console.log(`[useTerminal] import 后容器已不可见,放弃 init, sessionId=${sessionId}`);
      initRef.current = false;
      return;
    }

    const initial = backend.engine === "rust" ? readAppearance() : defaultAppearance;
    const { fontSize, lineHeight } = getTerminalFontSettings(isCompact);
    const term = new Terminal({
      theme: resolvedTheme === "light" ? xtermLightTheme : xtermDarkTheme,
      fontFamily: fonts[initial.font],
      fontSize: initial.fontSize ?? fontSize,
      lineHeight: initial.lineHeight ?? lineHeight,
      cursorBlink: initial.cursorBlink,
      cursorStyle: initial.cursorStyle,
      allowProposedApi: true,
      scrollback: initial.scrollback,
    });

    const fitAddon = new FitAddon();
    const serializeAddon = new SerializeAddon();
    term.loadAddon(fitAddon);
    term.loadAddon(serializeAddon);
    // Rust has no legacy open-url route. Open only HTTP(S) links directly
    // from the user gesture; Python keeps its desktop bridge behavior.
    term.loadAddon(new WebLinksAddon((_event: MouseEvent, uri: string) => {
      if (backend.engine === "python") {
        axios.post("/api/open-url", { url: uri }).catch(() => {});
      } else {
        try { window.open(terminalLink(uri), "_blank", "noopener,noreferrer"); }
        catch { /* Unsupported URL; never forward it to the backend. */ }
      }
    }));
    term.open(containerRef.current);
    if (process.env.NEXT_PUBLIC_WINKTERM_E2E === "1") {
      syncE2ETerminalDiagnostics(term);
      term.onWriteParsed(() => syncE2ETerminalDiagnostics(term));
    }
    fitAddon.fit();

    // When selection exists, Ctrl/Cmd+C copies to clipboard instead of sending SIGINT (\x03)
    term.attachCustomKeyEventHandler((event: KeyboardEvent) => {
      if (event.type !== "keydown") return true;
      const isC = event.key === "c" || event.key === "C" || event.code === "KeyC";
      if (!isC || event.altKey) return true;
      const rust = backend.engine === "rust";
      const terminalMode = rust && readAppearance().copyShortcut === "terminal";
      const explicitCopy = rust && event.ctrlKey && event.shiftKey && !event.metaKey;
      const isCopyKey = explicitCopy || (!event.shiftKey &&
        (event.metaKey || (event.ctrlKey && !terminalMode)));
      if (!isCopyKey) return true;

      const selection = term.getSelection();
      if (!selection) {
        // An explicit copy shortcut with no selection must not send SIGINT.
        if (explicitCopy) { event.preventDefault(); return false; }
        return true;
      }

      event.preventDefault();
      if (rust && navigator.clipboard?.writeText) {
        // Avoid moving focus to a temporary textarea during xterm selection.
        void navigator.clipboard.writeText(selection).catch(() => {});
      } else if (rust) {
        try {
          const focused = document.activeElement;
          syncCopyText(selection);
          if (focused instanceof HTMLElement && term.element?.contains(focused)) focused.focus({preventScroll:true});
        } catch { /* Clipboard unavailable. */ }
      } else if (!syncCopyText(selection) && navigator.clipboard?.writeText) {
        void navigator.clipboard.writeText(selection).catch(() => {});
      }
      return false;
    });

    // Copy only a completed, trusted mouse selection, never output-driven
    // or programmatic selection events. Read the preference at gesture time.
    if (backend.engine === "rust") {
      const element = term.element!;
      let selecting = false;
      let previous = "";
      const down = (event: MouseEvent) => {
        selecting = event.isTrusted && event.button === 0 && readAppearance().copyOnSelection;
        previous = selecting ? term.getSelection() : "";
      };
      const up = (event: MouseEvent) => {
        const armed = selecting;
        selecting = false;
        if (!armed || !event.isTrusted || event.button !== 0 ||
            !element.contains(event.target as Node) || !readAppearance().copyOnSelection ||
            !element.isConnected || !document.hasFocus()) return;
        const text = term.getSelection();
        if (!text || text === previous) return;
        // Preserve terminal focus and never forward selected text to the server.
        if (navigator.clipboard?.writeText) {
          void navigator.clipboard.writeText(text).catch(() => {});
        } else {
          try {
            const focused = document.activeElement;
            syncCopyText(text);
            if (focused instanceof HTMLElement && element.contains(focused)) focused.focus({preventScroll:true});
          } catch { /* Clipboard unavailable. */ }
        }
      };
      const cancel = () => { selecting = false; };
      // Stop the original multi-line event before xterm sees it. Only an
      // explicit in-window approval may replay the captured text, using
      // xterm's own paste path (including bracketed paste) and the same socket.
      const paste = (event: ClipboardEvent) => {
        if (!readAppearance().confirmMultilinePaste) return;
        const text = event.clipboardData?.getData("text/plain");
        if (!text || !/[\r\n]/.test(text)) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        const current=wsRef.current.captureSendScope();
        if(!current())return;
        void confirmRef.current(translateRef.current("terminal.confirmMultilinePaste")).then(approved=>{
          if(approved&&termRef.current===term&&element.isConnected&&element.getClientRects().length&&current())
            term.paste(text);
        });
      };
      element.addEventListener("paste", paste, true);
      element.addEventListener("mousedown", down, true);
      window.addEventListener("mouseup", up);
      window.addEventListener("blur", cancel);
      selectionCleanupRef.current = () => {
        element.removeEventListener("paste", paste, true);
        element.removeEventListener("mousedown", down, true);
        window.removeEventListener("mouseup", up);
        window.removeEventListener("blur", cancel);
      };
    }

    termRef.current = term;
    fitAddonRef.current = fitAddon;
    serializeAddonRef.current = serializeAddon;

    if(backend.engine==="rust"){
      const key=JSON.stringify(terminalType==="local"?{type:"local",session_id:sessionId}:{type:"ssh",session_id:sessionId,connection_id:sshConnectionId});
      const port=register(key,{available:()=>!projectedRef.current&&activeRef.current&&termRef.current===term&&!!term.element?.isConnected&&!!term.element.getClientRects().length&&term.buffer.active.type==="normal",capture:()=>wsRef.current.captureSendScope(),selection:()=>term.getSelection()});sharedRef.current=port;
      // Move the existing xterm-owned element. Never reconnect, start a child
      // process, or synthesize a key. xterm's own input/paste handlers stay intact.
      const presentation=terminalType!=="local"?null:nativeCliTerminal.register(key,{
        ready:()=>activeRef.current&&termRef.current===term&&wsRef.current.isConnected
          &&!!term.element?.isConnected&&!!term.element.getClientRects().length,
        capture:()=>wsRef.current.captureSendScope(),
        mount(host){
          const element=term.element, home=containerRef.current;
          if(!element||!home||element.parentElement!==home||!host.isConnected)return null;
          const fit=()=>{
            const parent=element.parentElement;
            if(!parent||parent.clientWidth<100||parent.clientHeight<50)return;
            fitAddon.fit();
            if(term.cols>=20&&term.rows>=5)wsRef.current.sendResize(term.cols,term.rows);
          };
          projectedRef.current=true;port.change();
          home.dataset.cliProjected="true";host.appendChild(element);
          const observer=new ResizeObserver(fit);observer.observe(host);
          fit();term.focus();
          return ()=>{
            observer.disconnect();delete home.dataset.cliProjected;
            home.appendChild(element);projectedRef.current=false;port.change();
            if(home.isConnected)fit();
          };
        }
      });
      presentationRef.current=presentation;
      // Socket and active-tab events do not cover visibility changes in the
      // terminal layer (Settings/SSH, startup layout). Observe the actual
      // xterm element, including when it is mounted in the Chat sidebar.
      const visible=()=>!!term.element?.isConnected&&!!term.element.getClientRects().length;
      let wasVisible=visible();
      const presentationObserver=presentation&&term.element?new ResizeObserver(()=>{
        if(presentationRef.current!==presentation)return;
        const nowVisible=visible();
        if(nowVisible!==wasVisible){wasVisible=nowVisible;presentation.changed();}
      }):null;
      if(presentationObserver&&term.element)presentationObserver.observe(term.element);
      const osc=term.parser.registerOscHandler(777,data=>{if(!data.startsWith("winkterm-shared;"))return false;port.frame(data);return true;});
      const prior=selectionCleanupRef.current;selectionCleanupRef.current=()=>{presentationObserver?.disconnect();presentation?.close();if(presentationRef.current===presentation)presentationRef.current=null;osc.dispose();port.close();if(sharedRef.current===port)sharedRef.current=null;prior?.();};
    }
    // Keyboard input → WebSocket
    term.onData((data) => {
      sharedRef.current?.user();
      // Detect Enter: sync screen content before sending user input so the backend
      // can capture the command before execution
      if (data === '\r' || data === '\n' || data === '\r\n') {
        if (serializeAddonRef.current) {
          const screenContent = serializeAddonRef.current.serialize();
          wsRef.current.send(`\x1b[?9999;screen;${encodeURIComponent(screenContent)}h`);
        }
      }
      wsRef.current.send(data);
    });

    term.focus();

    // Clean up previous handlers
    if (unsubRef.current.msg) unsubRef.current.msg();
    if (unsubRef.current.status) unsubRef.current.status();
    if (unsubRef.current.reconnectFailed) unsubRef.current.reconnectFailed();

    // Initialize WebSocket
    const ws = wsRef.current;
    const { cols, rows } = term;

    unsubRef.current.msg = ws.onMessage((data: string) => {
      term.write(data);
      // Sync screen content after each output (debounced)
      if (screenSyncTimerRef.current) {
        clearTimeout(screenSyncTimerRef.current);
      }
      screenSyncTimerRef.current = setTimeout(() => {
        if (serializeAddonRef.current && termRef.current) {
          const screenContent = serializeAddonRef.current.serialize();
          ws.send(`\x1b[?9999;screen;${encodeURIComponent(screenContent)}h`);
        }
      }, SCREEN_SYNC_DELAY);
    });

    let resizeOnConnect: (() => void) | null = () => {
      ws.sendResize(cols, rows);
      DEBUG && console.log("[useTerminal] 连接后发送 resize:", cols, rows);
    };

    unsubRef.current.status = ws.onStatus((connected: boolean) => {
      presentationRef.current?.changed();
      sharedRef.current?.change();
      if (connected) {
        if (resizeOnConnect) {
          resizeOnConnect();
          resizeOnConnect = null;
        }
      } else {
        // Do not write "disconnected/reconnecting" text into xterm: on reconnect the
        // backend ws_handler replays session._raw / screen_content; inserting a yellow
        // line in between breaks PSReadLine cursor positioning (overwrites at stale coords
        // after prompt redraw).
        resizeOnConnect = () => {
          if (termRef.current) {
            const { cols, rows } = termRef.current;
            ws.sendResize(cols, rows);
          }
        };
      }
    });

    // Surface a toast when reconnect attempts are exhausted: the terminal is
    // then permanently dead and the user must reopen it. This is the only
    // user-visible signal for that terminal-fatal state.
    unsubRef.current.reconnectFailed = ws.onReconnectFailed(() => {
      toast.error(t("toast.terminalDisconnected"), { duration: 8000 });
    });

    ws.reset();
    ws.connect();

    DEBUG && console.log(`[useTerminal] 初始化完成, sessionId=${sessionId}, type=${terminalType}, cols=`, cols, "rows=", rows);
  }, [containerRef, sessionId, terminalType, sshConnectionId, isCompact, resolvedTheme, backend]);

  // Update font size and refit on mobile/desktop switch
  useEffect(() => {
    const term = termRef.current;
    const fitAddon = fitAddonRef.current;
    const el = containerRef.current;
    if (!term || !fitAddon || !el) return;

    const defaults = getTerminalFontSettings(isCompact);
    const fontSize = appearance.fontSize ?? defaults.fontSize;
    const lineHeight = appearance.lineHeight ?? defaults.lineHeight;
    const fontFamily = fonts[appearance.font];
    if (term.options.scrollback !== appearance.scrollback) {
      term.options.scrollback = appearance.scrollback;
      syncE2ETerminalDiagnostics(term);
    }
    if (term.options.cursorStyle !== appearance.cursorStyle) term.options.cursorStyle = appearance.cursorStyle;
    if (term.options.cursorBlink !== appearance.cursorBlink) term.options.cursorBlink = appearance.cursorBlink;
    if (term.options.fontSize === fontSize && term.options.lineHeight === lineHeight &&
        term.options.fontFamily === fontFamily) return;

    term.options.fontSize = fontSize;
    term.options.lineHeight = lineHeight;
    term.options.fontFamily = fontFamily;

    if (el.clientWidth < 100 || el.clientHeight < 50) return;
    try {
      fitAddon.fit();
      const { cols, rows } = term;
      if (cols >= 20 && rows >= 5) {
        wsRef.current.sendResize(cols, rows);
      }
    } catch {
      // ignore fit errors during transitions
    }
  }, [isCompact, containerRef, appearance]);

  // Update xterm theme when theme changes
  useEffect(() => {
    if (termRef.current) {
      termRef.current.options.theme = resolvedTheme === "light" ? xtermLightTheme : xtermDarkTheme;
    }
  }, [resolvedTheme]);

  // Resize listener - use ResizeObserver to watch container size changes
  useEffect(() => {
    let resizeTimer: ReturnType<typeof setTimeout> | null = null;

    const handleResize = () => {
      if (resizeTimer) clearTimeout(resizeTimer);
      resizeTimer = setTimeout(() => {
        if (!fitAddonRef.current || !termRef.current || !containerRef.current) return;
        // Never fit when container is hidden or too small (e.g. display:none when tab
        // switches to another pane). Otherwise fitAddon computes cols from zero-dim
        // container (e.g. 2), and stale small cols truncate the prompt after switching back.
        const el = containerRef.current;
        if (el.clientWidth < 100 || el.clientHeight < 50) return;
        try {
          fitAddonRef.current.fit();
          const { cols, rows } = termRef.current;
          if (cols >= 20 && rows >= 5) {
            wsRef.current.sendResize(cols, rows);
          }
        } catch (e) {
          // ignore fit errors during transitions
        }
      }, 50);
    };

    window.addEventListener("resize", handleResize);

    const resizeObserver = new ResizeObserver(handleResize);
    if (containerRef.current) {
      resizeObserver.observe(containerRef.current);
    }

    return () => {
      if (resizeTimer) clearTimeout(resizeTimer);
      window.removeEventListener("resize", handleResize);
      resizeObserver.disconnect();
    };
  }, []);

  // Cleanup
  useEffect(() => {
    return () => {
      if (screenSyncTimerRef.current) {
        clearTimeout(screenSyncTimerRef.current);
      }
      if (unsubRef.current.msg) unsubRef.current.msg();
      if (unsubRef.current.status) unsubRef.current.status();
      if (unsubRef.current.reconnectFailed) unsubRef.current.reconnectFailed();
      selectionCleanupRef.current?.();
      selectionCleanupRef.current = null;
      wsRef.current.disconnect();
    };
  }, []);

  // Activate session when tab becomes active
  useEffect(() => {
    sharedRef.current?.change();
    presentationRef.current?.changed();
    if (isActive && wsRef.current.isConnected) {
      wsRef.current.sendActivate();
    }
  }, [isActive]);

  // Manually trigger fit (after layout changes)
  const fit = useCallback(() => {
    if (!fitAddonRef.current || !termRef.current || !containerRef.current) return;
    const el = containerRef.current;
    // Skip fit when container is too small/hidden to avoid abnormal xterm.cols
    if (el.clientWidth < 100 || el.clientHeight < 50) {
      DEBUG && console.log(`[useTerminal] 容器过小跳过 fit, sessionId=${sessionId}, w=${el.clientWidth}, h=${el.clientHeight}`);
      return;
    }
    try {
      fitAddonRef.current.fit();
      const { cols, rows } = termRef.current;
      if (cols >= 20 && rows >= 5) {
        wsRef.current.sendResize(cols, rows);
        DEBUG && console.log(`[useTerminal] fit 完成, sessionId=${sessionId}, cols=${cols}, rows=${rows}`);
      } else {
        DEBUG && console.log(`[useTerminal] fit 结果异常 cols=${cols} rows=${rows},不发 resize`);
      }
    } catch (e) {
      DEBUG && console.log(`[useTerminal] fit 失败, sessionId=${sessionId}`, e);
    }
  }, [containerRef, sessionId]);

  // Send resize with specified dimensions (for hidden terminals)
  const fitWithSize = useCallback((cols: number, rows: number) => {
    if (!projectedRef.current && termRef.current && wsRef.current.isConnected) {
      wsRef.current.sendResize(cols, rows);
      DEBUG && console.log(`[useTerminal] fitWithSize 完成, sessionId=${sessionId}, cols=${cols}, rows=${rows}`);
    }
  }, [sessionId]);

  const sendInput = useCallback((data: string) => {
    termRef.current?.input(data);
  }, []);

  return { init, term: termRef, fit, fitWithSize, sendInput };
}
