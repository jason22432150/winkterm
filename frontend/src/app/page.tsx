"use client";

import { useState, useEffect, useRef } from "react";
import SplitLayout from "@/components/Layout";
import AIPanel from "@/components/AIPanel";
import LanguageSelector from "@/components/LanguageSelector";
import axios from "@/lib/axios";
import { useI18n } from "@/lib/i18n";
import { useTheme } from "@/lib/theme";
import { BackendEngineGate, useBackendEngine } from "@/lib/backendEngine";

interface UpdateInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  release_notes: string;
  asset_name: string;
  asset_size: number;
  platform_supported: boolean;
}

interface UpdateJob {
  job_id: string;
  status: string;
  done: boolean;
  downloaded: number;
  total: number;
  speed: number;
  progress: number;
  error?: string;
}

const summarizeReleaseNotes = (notes: string) => (
  notes
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#"))
    .slice(0, 5)
);

const isDesktopRuntime = () => (
  typeof window !== "undefined" && !!window.pywebview?.api
);

const formatBytes = (bytes: number) => {
  if (!bytes) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 10 || unit === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
};

export default function Home() {
  return <BackendEngineGate><HomeContent /></BackendEngineGate>;
}

function HomeContent() {
  const { engine } = useBackendEngine();
  const { t, setLocale } = useI18n();
  const { setThemeMode } = useTheme();
  const [showLangSelector, setShowLangSelector] = useState(false);
  const [ready, setReady] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updating, setUpdating] = useState(false);
  const [updateJob, setUpdateJob] = useState<UpdateJob | null>(null);
  const [isDesktop, setIsDesktop] = useState(false);
  const updateTimer = useRef<number | null>(null);
  const updateAbort = useRef<AbortController | null>(null);

  useEffect(() => () => {
    if (updateTimer.current !== null) window.clearInterval(updateTimer.current);
    updateAbort.current?.abort();
  }, []);

  useEffect(() => {
    const savedLang = localStorage.getItem("winkterm-language");
    const savedTheme = localStorage.getItem("winkterm-theme");

    if (savedLang) {
      setLocale(savedLang as "zh" | "en" | "fr");
    }

    if (savedLang && savedTheme) {
      setReady(true);
      return;
    }

    if (engine === "rust") {
      if (!savedLang) setShowLangSelector(true);
      setReady(true);
      return;
    }

    const abort = new AbortController();
    axios.get("/api/settings", {signal:abort.signal}).then((res) => {
      if (abort.signal.aborted) return;
      if (!savedLang) {
        const lang = res.data.language;
        if (lang) {
          setLocale(lang as "zh" | "en" | "fr");
        } else {
          setShowLangSelector(true);
        }
      }
      if (!savedTheme && res.data.theme) {
        setThemeMode(res.data.theme as "system" | "dark" | "light");
      }
      setReady(true);
    }).catch(() => {
      if (abort.signal.aborted) return;
      if (!savedLang) setShowLangSelector(true);
      setReady(true);
    });
    return () => abort.abort();
  }, [engine, setLocale, setThemeMode]);

  useEffect(() => {
    setIsDesktop(isDesktopRuntime());
    if (engine !== "python") return;
    const abort = new AbortController();
    axios.get("/api/app/update/check", {signal:abort.signal}).then((res) => {
      if (abort.signal.aborted) return;
      const latest = res.data?.latest_version;
      const skipped = latest && localStorage.getItem("winkterm-skip-update-version") === latest;
      if (res.data?.update_available && !skipped) {
        setUpdateInfo(res.data);
      }
    }).catch(() => {});
    return () => abort.abort();
  }, [engine]);

  useEffect(() => {
    const timer = window.setTimeout(() => setIsDesktop(isDesktopRuntime()), 300);
    return () => window.clearTimeout(timer);
  }, []);

  const handleLanguageSelect = (language: "zh" | "en" | "fr") => {
    setLocale(language);
    setShowLangSelector(false);
    // Save to backend config
    if (engine === "python") axios.post("/api/settings", { language }).catch(() => {});
  };

  const handleInstallUpdate = async () => {
    if (engine !== "python" || !updateInfo) return;
    if (!updateInfo.platform_supported) {
      window.open(updateInfo.release_url, "_blank", "noopener,noreferrer");
      return;
    }
    setUpdating(true);
    setUpdateJob(null);
    const abort = new AbortController();
    updateAbort.current?.abort();
    if (updateTimer.current !== null) window.clearInterval(updateTimer.current);
    updateAbort.current = abort;
    try {
      const res = await axios.post("/api/app/update/install", undefined, {signal:abort.signal});
      if (abort.signal.aborted) return;
      const jobId = res.data?.job_id;
      if (!jobId) {
        setUpdating(false);
        return;
      }
      let polling = false;
      updateTimer.current = window.setInterval(async () => {
        if (polling || abort.signal.aborted) return;
        polling = true;
        try {
          const jobRes = await axios.get(`/api/app/update/install/${jobId}`, {signal:abort.signal});
          if (abort.signal.aborted) return;
          const job = jobRes.data as UpdateJob;
          setUpdateJob(job);
          if (job.done) {
            if (updateTimer.current !== null) window.clearInterval(updateTimer.current);
            updateTimer.current = null;
            setUpdating(false);
            if (!job.error) setUpdateInfo(null);
          }
        } catch {
          if (abort.signal.aborted) return;
          if (updateTimer.current !== null) window.clearInterval(updateTimer.current);
          updateTimer.current = null;
          setUpdating(false);
        } finally { polling = false; }
      }, 500);
    } catch {
      if (!abort.signal.aborted) setUpdating(false);
    }
  };

  const handleSkipUpdate = () => {
    if (updateInfo?.latest_version) {
      localStorage.setItem("winkterm-skip-update-version", updateInfo.latest_version);
    }
    setUpdateInfo(null);
  };

  if (!ready) {
    return <div style={{ width: "100%", height: "var(--app-height, 100vh)", background: "var(--bg-primary)" }} aria-busy="true" />;
  }

  return (
    <>
      {showLangSelector && <LanguageSelector onSelect={handleLanguageSelect} />}
      {updateInfo && (
        <div className="update-banner" role="status">
          <div className="update-banner-main">
            <strong>{t("update.available")}</strong>
            <span>{updateInfo.current_version} → {updateInfo.latest_version}</span>
            <ul>
              {summarizeReleaseNotes(updateInfo.release_notes).map((line) => (
                <li key={line}>{line.replace(/^- /, "")}</li>
              ))}
            </ul>
            {updating && (
              <div className="update-progress">
                <div>
                  <span>{updateJob?.progress || 0}%</span>
                  <span>{updateJob?.status || "downloading"}</span>
                </div>
                <progress max={100} value={updateJob?.progress || 0} />
                <div>
                  <span>
                    {formatBytes(updateJob?.downloaded || 0)} / {formatBytes(updateJob?.total || updateInfo.asset_size || 0)}
                  </span>
                  <span>{formatBytes(updateJob?.speed || 0)}/s</span>
                </div>
              </div>
            )}
            {updateJob?.error && <span className="update-error">{updateJob.error}</span>}
          </div>
          {isDesktop ? (
            <button className="update-primary" onClick={handleInstallUpdate} disabled={updating}>
              {updating ? t("update.downloading") : t("update.install")}
            </button>
          ) : (
            <button className="update-primary" onClick={() => window.open(updateInfo.release_url, "_blank", "noopener,noreferrer")}>
              {t("update.viewRelease")}
            </button>
          )}
          <button onClick={handleSkipUpdate}>
            {t("update.skipVersion")}
          </button>
          <button onClick={() => setUpdateInfo(null)} aria-label={t("update.dismiss")}>
            ×
          </button>
        </div>
      )}
      <SplitLayout aiPanel={<AIPanel />} />
    </>
  );
}
