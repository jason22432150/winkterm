"use client";

import { useState } from "react";
import { useI18n } from "@/lib/i18n";
import { defaultAppearance, fonts, saveAppearance, useRustAppearance, type Appearance } from "@/lib/rustTerminalPreferences";

export default function TerminalAppearance() {
  const { locale } = useI18n();
  const tr = (en: string, zh: string, fr: string) => locale === "zh" ? zh : locale === "fr" ? fr : en;
  const p = useRustAppearance(true);
  const [failed, setFailed] = useState(false);
  const save = (value: Appearance) => {
    try { saveAppearance(value); setFailed(false); }
    catch { setFailed(true); }
  };
  return <section data-rust-terminal-appearance>
    <h3>{tr("Terminal appearance", "終端機外觀", "Apparence du terminal")}</h3>
    <p>{tr("Rust terminals only. Font choices use locally installed fonts with fallback.", "僅適用 Rust 終端機。使用本機已安裝字型，若無則採用備用字型。", "Terminaux Rust uniquement. Polices locales avec repli.")}</p>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-font">{tr("Font", "字型", "Police")}</label>
      <select className="settings-select" id="rust-terminal-font" value={p.font} onChange={e => save({...p,font:e.target.value as Appearance["font"]})}>
        {Object.keys(fonts).map(font => <option key={font} value={font}>{font}</option>)}
      </select>
    </div>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-size">{tr("Font size", "字型大小", "Taille")}</label>
      <select className="settings-select" id="rust-terminal-size" value={p.fontSize ?? "auto"} onChange={e => save({...p,fontSize:e.target.value==="auto"?null:Number(e.target.value)})}>
        <option value="auto">{tr("Automatic", "自動", "Automatique")}</option>
        {Array.from({length:15},(_,i)=>i+10).map(size=><option key={size} value={size}>{size} px</option>)}
      </select>
    </div>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-line-height">{tr("Line height", "行高", "Interligne")}</label>
      <select className="settings-select" id="rust-terminal-line-height" value={p.lineHeight ?? "auto"} onChange={e=>save({...p,lineHeight:e.target.value==="auto"?null:Number(e.target.value)})}>
        <option value="auto">{tr("Automatic", "自動", "Automatique")}</option>
        {[1,1.15,1.2,1.4,1.6,1.8].map(height=><option key={height} value={height}>{height}</option>)}
      </select>
    </div>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-cursor">{tr("Cursor shape", "游標形狀", "Forme du curseur")}</label>
      <select className="settings-select" id="rust-terminal-cursor" value={p.cursorStyle} onChange={e=>save({...p,cursorStyle:e.target.value as Appearance["cursorStyle"]})}>
        <option value="bar">{tr("Bar", "直線", "Barre")}</option>
        <option value="block">{tr("Block", "方塊", "Bloc")}</option>
        <option value="underline">{tr("Underline", "底線", "Souligné")}</option>
      </select>
    </div>
    <label><input id="rust-terminal-blink" type="checkbox" checked={p.cursorBlink} onChange={e=>save({...p,cursorBlink:e.target.checked})}/> {tr("Blink cursor", "游標閃爍", "Curseur clignotant")}</label>
    <button type="button" className="settings-btn settings-btn-secondary" id="rust-terminal-reset" onClick={()=>save(defaultAppearance)}>{tr("Reset appearance", "恢復預設外觀", "Réinitialiser")}</button>
    {failed && <p role="alert">{tr("Cannot save browser preferences.", "無法儲存瀏覽器偏好。", "Impossible d’enregistrer les préférences.")}</p>}
  </section>;
}
