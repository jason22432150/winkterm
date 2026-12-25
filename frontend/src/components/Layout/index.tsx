"use client";

import { ReactNode, ReactElement, useState, useRef, useCallback, useEffect, useMemo, isValidElement, cloneElement } from "react";
import { usePanes, LAYOUT_CONFIG, type LayoutType } from "@/hooks/usePanes";
import { useSessionsStream, type SessionInfo } from "@/hooks/useSessionsStream";
import { useBreakpoint } from "@/hooks/useBreakpoint";
import { useI18n } from "@/lib/i18n";
import { useToast } from "@/lib/toast";
import { useBackendEngine } from "@/lib/backendEngine";
import Terminal from "@/components/Terminal";
import SettingsPanel from "@/components/RustAISettings/BackendSettings";
import SSHPanel from "@/components/SSHPanel";
import RustSSHPanel from "@/components/RustSSHPanel";
import TitleBar from "@/components/TitleBar";
import SplitContainer from "@/components/SplitContainer";
import "./Layout.css";
import type { ToolTargetOption } from "@/components/AIPanel/RustToolPanel";

interface LayoutProps {
  aiPanel: ReactNode;
}

// SVG icons
const Icons = {
  terminal: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
      <polyline points="4 17 10 11 4 5" />
      <line x1="12" y1="19" x2="20" y2="19" />
    </svg>
  ),
  ssh: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
      <rect x="3" y="11" width="18" height="11" rx="2" ry="2" />
      <path d="M7 11V7a5 5 0 0 1 10 0v4" />
    </svg>
  ),
  settings: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z" />
    </svg>
  ),
  chat: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
      <path d="M12 2a2 2 0 0 1 2 2c0 .74-.4 1.39-1 1.73V7h1a7 7 0 0 1 7 7h1a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-1v1a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-1H2a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1h1a7 7 0 0 1 7-7h1V5.73c-.6-.34-1-.99-1-1.73a2 2 0 0 1 2-2z" />
      <circle cx="8" cy="14" r="1.5" fill="currentColor" />
      <circle cx="16" cy="14" r="1.5" fill="currentColor" />
    </svg>
  ),
  // Layout icons
  layoutSingle: (
    <svg viewBox="0 0 16 16" fill="currentColor">
      <rect x="1" y="1" width="14" height="14" rx="1" />
    </svg>
  ),
  layoutHorizontal: (
    <svg viewBox="0 0 16 16" fill="currentColor">
      <rect x="1" y="1" width="6.5" height="14" rx="1" />
      <rect x="8.5" y="1" width="6.5" height="14" rx="1" />
    </svg>
  ),
  layoutVertical: (
    <svg viewBox="0 0 16 16" fill="currentColor">
      <rect x="1" y="1" width="14" height="6.5" rx="1" />
      <rect x="1" y="8.5" width="14" height="6.5" rx="1" />
    </svg>
  ),
  layoutGrid: (
    <svg viewBox="0 0 16 16" fill="currentColor">
      <rect x="1" y="1" width="6.5" height="6.5" rx="1" />
      <rect x="8.5" y="1" width="6.5" height="6.5" rx="1" />
      <rect x="1" y="8.5" width="6.5" height="6.5" rx="1" />
      <rect x="8.5" y="8.5" width="6.5" height="6.5" rx="1" />
    </svg>
  ),
};

type ActivityItem = "terminal" | "chat" | "ssh" | "settings";

const LAYOUT_BUTTONS: { layout: LayoutType; icon: ReactNode; titleKey: "layout.single" | "layout.horizontal" | "layout.vertical" | "layout.grid" }[] = [
  { layout: "single", icon: Icons.layoutSingle, titleKey: "layout.single" },
  { layout: "horizontal", icon: Icons.layoutHorizontal, titleKey: "layout.horizontal" },
  { layout: "vertical", icon: Icons.layoutVertical, titleKey: "layout.vertical" },
  { layout: "grid", icon: Icons.layoutGrid, titleKey: "layout.grid" },
];

const ACTIVITY_ITEMS: { id: ActivityItem; icon: ReactNode; labelKey: "layout.terminal" | "layout.aiAssistant" | "layout.sshConnections" | "layout.settings"; mobileLabelKey?: "layout.chatShort" | "layout.sshShort" }[] = [
  { id: "terminal", icon: Icons.terminal, labelKey: "layout.terminal" },
  { id: "ssh", icon: Icons.ssh, labelKey: "layout.sshConnections", mobileLabelKey: "layout.sshShort" },
  { id: "settings", icon: Icons.settings, labelKey: "layout.settings" },
];

const MOBILE_NAV_ITEMS: typeof ACTIVITY_ITEMS = [
  { id: "terminal", icon: Icons.terminal, labelKey: "layout.terminal" },
  { id: "chat", icon: Icons.chat, labelKey: "layout.aiAssistant", mobileLabelKey: "layout.chatShort" },
  { id: "ssh", icon: Icons.ssh, labelKey: "layout.sshConnections", mobileLabelKey: "layout.sshShort" },
  { id: "settings", icon: Icons.settings, labelKey: "layout.settings" },
];

export default function SplitLayout({ aiPanel }: LayoutProps) {
  const { engine } = useBackendEngine();
  const rustSshEnabled = engine === "rust" && process.env.NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH === "1";
  const { t } = useI18n();
  const toast = useToast();
  const {
    layout,
    panes,
    setLayout,
    addTab,
    closeTab,
    closeTabById,
    hasTab,
    switchTab,
    renameTab,
    moveTab,
  } = usePanes();

  const [activeActivity, setActiveActivity] = useState<ActivityItem>("terminal");
  const [localSetup,setLocalSetup]=useState(0);
  const [modelSetup,setModelSetup]=useState(0);
  const [showAI, setShowAI] = useState(true);
  const [aiWidth, setAiWidth] = useState(320);
  const [isDesktop, setIsDesktop] = useState(
    () => typeof window !== "undefined" && !!window.pywebview?.api
  );
  const resizingRef = useRef(false);
  const breakpoint = useBreakpoint();
  const useResponsiveShell = !isDesktop;
  const isCompact = useResponsiveShell && breakpoint === "mobile";
  const isTablet = useResponsiveShell && (breakpoint === "tablet" || isCompact);
  const useMobileNav = useResponsiveShell && breakpoint !== "desktop";

  useEffect(() => {
    const saved = localStorage.getItem("winkterm-ai-width");
    if (saved) {
      setAiWidth(Math.min(600, Math.max(240, Number(saved))));
    }
    const savedAI = localStorage.getItem("winkterm-ai-visible");
    if (savedAI !== null) {
      setShowAI(savedAI !== "false");
    }
    // Detect desktop mode
    const checkDesktop = () => setIsDesktop(!!window.pywebview?.api);
    const timer = setTimeout(checkDesktop, 300);
    return () => clearTimeout(timer);
  }, []);

  const handleResizeStart = useCallback((e: React.MouseEvent) => {
    if (isCompact) return;
    e.preventDefault();
    resizingRef.current = true;
    const startX = e.clientX;
    const startWidth = aiWidth;

    const onMouseMove = (ev: MouseEvent) => {
      if (!resizingRef.current) return;
      const delta = startX - ev.clientX;
      const next = Math.min(600, Math.max(240, startWidth + delta));
      setAiWidth(next);
    };

    const onMouseUp = () => {
      resizingRef.current = false;
      document.removeEventListener("mousemove", onMouseMove);
      document.removeEventListener("mouseup", onMouseUp);
      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      setAiWidth((w) => {
        localStorage.setItem("winkterm-ai-width", String(w));
        return w;
      });
    };

    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";
    document.addEventListener("mousemove", onMouseMove);
    document.addEventListener("mouseup", onMouseUp);
  }, [aiWidth, isCompact]);

  const layoutStyle = { "--ai-panel-width": `${aiWidth}px` } as React.CSSProperties;

  const handleToggleAI = useCallback(() => {
    setShowAI((v) => {
      localStorage.setItem("winkterm-ai-visible", String(!v));
      return !v;
    });
  }, []);

  const handleActivityClick = useCallback((activity: ActivityItem) => {
    setActiveActivity((current) => (
      current === activity && activity !== "terminal" ? "terminal" : activity
    ));
  }, []);

  const handleCloseMobileAI = useCallback(() => {
    setActiveActivity("terminal");
  }, []);

  // Only terminal identifiers and titles cross into the AI panel, not tab credentials.
  const toolTargets = useMemo<ToolTargetOption[]>(() => {
    const options = new Map<string, ToolTargetOption>();
    for (const tab of panes.flatMap(p => p.tabs)) {
      if (tab.type !== "local" && (tab.type !== "ssh" || !tab.sshConnectionId)) continue;
      const target = tab.type === "local" ? {type: "local" as const, session_id: tab.id} :
        {type: "ssh" as const, session_id: tab.id, connection_id: tab.sshConnectionId!};
      const key = JSON.stringify(target);
      options.set(key, { key, title: tab.title, target });
    }
    return [...options.values()];
  }, [panes]);

  const renderAIPanel = useCallback((onClose?: () => void) => {
    if (!isValidElement(aiPanel)) return aiPanel;
    return cloneElement(
      aiPanel as ReactElement<{ onClose?: () => void; toolTargets?: ToolTargetOption[]; visible?:boolean; onLocalSetup?:()=>void; onModelSetup?:()=>void }>,
      { onClose, toolTargets,visible:isCompact?activeActivity==="chat":showAI,onLocalSetup:()=>{setModelSetup(0);setLocalSetup(x=>x+1);setActiveActivity("settings");}, onModelSetup:()=>{setLocalSetup(0);setModelSetup(x=>x+1);setActiveActivity("settings");} },
    );
  }, [aiPanel, toolTargets,isCompact,activeActivity,showAI]);

  // Backend session events → sync tab bar (agent-created visible terminals auto-add tab)
  const handleSessionCreated = useCallback((s: SessionInfo) => {
    if (!s.user_visible) return;
    if (hasTab(s.id)) return;
    const firstPaneId = panes[0]?.id;
    if (!firstPaneId) return;
    addTab(firstPaneId, {
      id: s.id,
      type: s.type,
      sshConnectionId: s.connection_id || undefined,
      title: s.title || s.name || (s.type === "ssh" ? `${s.username}@${s.host}` : "Terminal"),
    });
  }, [panes, addTab, hasTab]);

  const handleSessionClosed = useCallback((id: string) => {
    if (hasTab(id)) closeTabById(id);
  }, [hasTab, closeTabById]);

  useSessionsStream({
    onCreated: handleSessionCreated,
    onClosed: handleSessionClosed,
    onReconnecting: () => {
      // Only show one "reconnecting" toast per disconnect episode; the SSE
      // hook schedules many reconnects in a row and we don't want to spam.
      toast.info(t("toast.sessionStreamDisconnected"), { duration: 3000 });
    },
    onMaxReconnectFailed: () => {
      toast.error(t("toast.sessionStreamFailed"));
    },
  });

  // Tab close: notify backend to close session first, then remove local tab (backend close also broadcasts; idempotent on frontend)
  const handleTabClose = useCallback((paneId: string, tabId: string) => {
    // Find the SSH connection capability before clearing the local tab.
    // Never put it in the URL; only the specific closing request carries it.
    const tab = panes.find((pane) => pane.id === paneId)?.tabs.find((t) => t.id === tabId);
    const sshConnectionId = tab?.type === "ssh" ? tab.sshConnectionId : undefined;
    if (tab?.rustVncCredentialId) {
      closeTabById(tabId);
      return; // Rust VNC lifetime belongs to the socket, not /api/sessions.
    }
    closeTab(paneId, tabId);
    import("@/lib/axios").then(({ default: axios }) => {
      axios.delete("/api/sessions/" + encodeURIComponent(tabId), {
        headers: sshConnectionId ? { "x-ssh-connection-id": sshConnectionId } : {},
      }).catch(() => {});
    });
  }, [closeTab, closeTabById, panes]);

  // Handle SSH connection — add to first pane
  const handleSSHConnect = (conn: { id: string; sessionId?: string; title: string; host: string; color?: string }) => {
    const firstPaneId = panes[0].id;
    addTab(firstPaneId, {
      id: conn.sessionId,
      type: "ssh",
      sshConnectionId: conn.id,
      title: conn.title || conn.host,
      color: conn.color,
    });
    setActiveActivity("terminal");
  };

  // Handle VNC connection — add to first pane
  const handleVNCConnect = (conn: { id: string; title: string; host: string; color?: string }, vncPort: number, vncPassword?: string) => {
    const firstPaneId = panes[0].id;
    addTab(firstPaneId, {
      type: "vnc",
      sshConnectionId: conn.id,
      vncPort,
      vncPassword,
      title: `${conn.title || conn.host} (VNC:${vncPort})`,
      color: conn.color,
    });
    setActiveActivity("terminal");
  };

  const handleRustVNCConnect = (credentialId: string, title: string, vncPort: number) => {
    addTab(panes[0].id, {
      id: "vnc-" + crypto.randomUUID().replace(/-/g, ""),
      type: "vnc", rustVncCredentialId: credentialId, vncPort,
      title: title + " (VNC:" + vncPort + ")",
    });
    setActiveActivity("terminal");
  };

  // Narrow viewport: single pane (merged tabs) without changing persisted layout preference
  const { effectiveLayout, effectivePanes } = useMemo(() => {
    if (!isTablet || layout === "single") {
      return { effectiveLayout: layout, effectivePanes: panes };
    }
    const allTabs = panes.flatMap((p) => p.tabs);
    const activePane = panes.find((p) => p.tabs.some((t) => t.id === p.activeTabId)) ?? panes[0];
    const dedupedTabs = allTabs.filter((tab, i, arr) => arr.findIndex((t) => t.id === tab.id) === i);
    return {
      effectiveLayout: "single" as LayoutType,
      effectivePanes: [{
        ...activePane,
        tabs: dedupedTabs.length > 0 ? dedupedTabs : activePane.tabs,
        activeTabId: activePane.activeTabId,
      }],
    };
  }, [isTablet, layout, panes]);

  const hideTerminalLayer =
    isCompact && activeActivity === "chat"
      ? true
      : !isCompact && (activeActivity === "ssh" || activeActivity === "settings");

  const sshPanel = engine === "python"
    ? <SSHPanel onConnect={handleSSHConnect} onVNCConnect={handleVNCConnect} />
    : rustSshEnabled
      ? <RustSSHPanel onConnect={handleSSHConnect}
        onVncConnect={process.env.NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC === "1" ? handleRustVNCConnect : undefined} />
      : <div className="settings-panel" role="status">{t("backend.rustSshDisabled")}</div>;

  return (
    <div
      className={`layout-container${isDesktop ? " desktop-app" : ""}${isCompact ? " compact" : ""}${isTablet ? " tablet" : ""}`}
      style={layoutStyle}
    >
      <TitleBar onToggleAI={handleToggleAI} aiVisible={showAI} />
      <div className="layout-workspace">
        <div className="workspace-main">
          {/* Desktop: left activity bar */}
          {!useMobileNav && (
            <div className="activity-bar">
              <div className="activity-bar-top">
                {ACTIVITY_ITEMS.filter((item) => item.id !== "settings").map((item) => (
                  <div
                    key={item.id}
                    className={`activity-item ${activeActivity === item.id ? "active" : ""}`}
                    onClick={() => handleActivityClick(item.id)}
                    title={t(item.labelKey)}
                  >
                    {item.icon}
                  </div>
                ))}
              </div>
              <div className="activity-bar-bottom">
                <div className="layout-buttons">
                  {LAYOUT_BUTTONS.map((btn) => (
                    <div
                      key={btn.layout}
                      className={`layout-btn ${layout === btn.layout ? "active" : ""}`}
                      onClick={() => setLayout(btn.layout)}
                      title={t(btn.titleKey)}
                    >
                      {btn.icon}
                    </div>
                  ))}
                </div>
                <div
                  className={`activity-item ${activeActivity === "settings" ? "active" : ""}`}
                  title={t("layout.settings")}
                  onClick={() => handleActivityClick("settings")}
                >
                  {Icons.settings}
                </div>
              </div>
            </div>
          )}

        {/* Main content — terminal always mounted; SSH/settings/chat toggle visibility */}
        <div className="terminal-section">
          <div
            className="terminal-layer"
            style={{ display: hideTerminalLayer ? "none" : "flex" }}
          >
            <SplitContainer
              layout={effectiveLayout}
              panes={effectivePanes}
              isCompact={isCompact}
              showMobileKeys={isCompact && activeActivity === "terminal"}
              onTabClick={switchTab}
              onTabClose={handleTabClose}
              onTabAdd={addTab}
              onTabRename={renameTab}
              onTabDrop={moveTab}
              {...(!isCompact ? { onToggleAI: handleToggleAI, aiVisible: showAI } : {})}
            />
          </div>
          {isCompact && (
            <div className="chat-section" style={{ display: activeActivity === "chat" ? undefined : "none" }}>
              {renderAIPanel(handleCloseMobileAI)}
            </div>
          )}
          {activeActivity === "ssh" &&
            (isCompact ? (
              <div className="side-panel-overlay">
                {sshPanel}
              </div>
            ) : (
              sshPanel
            ))}
          {activeActivity === "settings" &&
            (isCompact ? (
              <div className="side-panel-overlay">
                <SettingsPanel localSetup={localSetup} modelSetup={modelSetup} />
              </div>
            ) : (
              <SettingsPanel localSetup={localSetup} modelSetup={modelSetup} />
            ))}
        </div>

        </div>

        {/* AI sidebar at workspace layer to avoid overflow clipping */}
        <div
          className="ai-resize-handle"
          onMouseDown={handleResizeStart}
          style={{ display: showAI && !isCompact ? undefined : "none" }}
        />
        <div
          className="ai-section"
          style={{ display: showAI && !isCompact ? undefined : "none" }}
        >
          {!isCompact && renderAIPanel(handleToggleAI)}
        </div>
      </div>

      {/* Mobile/tablet: fixed bottom nav at layout root to avoid AI overlay overlap */}
      {useMobileNav && (
        <nav className="mobile-nav-bar" aria-label={t("layout.navigation")}>
          {(isCompact ? MOBILE_NAV_ITEMS : ACTIVITY_ITEMS).map((item) => (
            <button
              key={item.id}
              type="button"
              className={`mobile-nav-item${activeActivity === item.id ? " active" : ""}`}
              onClick={() => setActiveActivity(item.id)}
              aria-current={activeActivity === item.id ? "page" : undefined}
            >
              <span className="mobile-nav-icon">{item.icon}</span>
              <span className="mobile-nav-label">{t(item.mobileLabelKey ?? item.labelKey)}</span>
            </button>
          ))}
        </nav>
      )}
    </div>
  );
}
