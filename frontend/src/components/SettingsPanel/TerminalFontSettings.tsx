"use client";

import { useEffect, useMemo, useState } from "react";
import { useI18n } from "@/lib/i18n";
import { useToast } from "@/lib/toast";
import { useTerminalFont } from "@/lib/terminalFontContext";
import { fontChoices, normalizeFontFamily, terminalFontStack, terminalFontSize } from "@/lib/terminalFonts";

export default function TerminalFontSettings() {
  const { t } = useI18n();
  const toast = useToast();
  const { preferences, updateFont } = useTerminalFont();
  const [installed, setInstalled] = useState<string[]>([]);
  const [custom, setCustom] = useState("");
  useEffect(() => {
    let active = true;
    const readFonts = async () => {
      try {
        const names = await window.pywebview?.api?.get_font_families?.();
        if (active && Array.isArray(names)) setInstalled(names.filter((v): v is string => typeof v === "string"));
      } catch { /* Browser and older desktop versions retain the standard choices. */ }
    };
    void readFonts();
    window.addEventListener("pywebviewready", readFonts);
    return () => { active = false; window.removeEventListener("pywebviewready", readFonts); };
  }, []);
  const choices = useMemo(() => fontChoices(installed, preferences.family), [installed, preferences.family]);
  const save = (family: string, size: number) => void updateFont({family, size}).catch(() => toast.error(t("toast.settingsSaveFailed")));
  return <>
    <div className="settings-field">
      <label className="settings-label" htmlFor="terminal-font-family">{t("settings.terminalFont")}</label>
      <select id="terminal-font-family" className="settings-select" value={preferences.family} onChange={e => save(e.target.value, preferences.size)}>
        <option value="">{t("settings.terminalFontAuto")}</option>
        {choices.map(name => <option key={name} value={name}>{name}</option>)}
      </select>
      <div className="settings-help">{t("settings.terminalFontHelp")}</div>
      <form className="settings-font-custom" onSubmit={e => { e.preventDefault(); const name = normalizeFontFamily(custom); if (name) {save(name, preferences.size); setCustom("");} }}>
        <input className="settings-input" aria-label={t("settings.terminalFontCustom")} placeholder={t("settings.terminalFontCustom")} value={custom} maxLength={128} onChange={e => setCustom(e.target.value)} />
        <button type="submit" className="settings-btn settings-btn-secondary" disabled={!normalizeFontFamily(custom)}>{t("settings.terminalFontApply")}</button>
      </form>
    </div>
    <div className="settings-field">
      <label className="settings-label" htmlFor="terminal-font-size">{t("settings.terminalFontSize")}</label>
      <select className="settings-select" id="terminal-font-size" value={preferences.size} onChange={e => save(preferences.family, Number(e.target.value))}>
        <option value={0}>{t("settings.terminalFontAutoSize")}</option>
        {Array.from({length:19},(_,i)=>i+10).map(size => <option key={size} value={size}>{size} px</option>)}
      </select>
    </div>
    <div className="settings-field">
      <label className="settings-label">{t("settings.terminalFontPreview")}</label>
      <div className="settings-font-preview" style={{fontFamily:terminalFontStack(preferences.family),fontSize:terminalFontSize(preferences.size,false)}}><span>~/project {'\ue0b0'} {'\uf07c'}  git {'\ue0a0'} main {'\uf00c'} </span><br/>Aa 0123456789　中文　┃└─</div>
    </div>
  </>;
}
