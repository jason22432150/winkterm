"use client";

import {useAppDialog} from "@/lib/appConfirmation";
import { useState } from "react";
import { useI18n } from "@/lib/i18n";
import { defaultAppearance, fonts, readAppearance, saveAppearance, useRustAppearance, type Appearance } from "@/lib/rustTerminalPreferences";

export default function TerminalAppearance() {
  const { locale } = useI18n();
  const {confirm}=useAppDialog(locale);
  const tr = (en: string, zh: string, fr: string) => locale === "zh" ? zh : locale === "fr" ? fr : en;
  const p = useRustAppearance(true);
  const [failed, setFailed] = useState(false);
  const save = (value: Appearance) => {
    try { saveAppearance(value); setFailed(false); }
    catch { setFailed(true); }
  };
  // A setting change owns only its field. Read the current persisted
  // snapshot at the time of the user gesture, not a stale render from a
  // remounted settings pane or a pending cross-tab storage notification.
  const patch = (value: Partial<Appearance>) => save({...readAppearance(), ...value});
  const resetAppearance = () => {
    // Storage can be newer than this render (a pending React update or an
    // event from another tab). Preserve the latest persisted behavior.
    const current = readAppearance();
    save({
      ...defaultAppearance,
      scrollback: current.scrollback,
      copyOnSelection: current.copyOnSelection,
      copyShortcut: current.copyShortcut,
      confirmMultilinePaste: current.confirmMultilinePaste,
    });
  };
  return <section data-rust-terminal-appearance>
    <h3>{tr("Terminal appearance", "終端機外觀", "Apparence du terminal")}</h3>
    <p>{tr("Rust terminals only. Font choices use locally installed fonts with fallback.", "僅適用 Rust 終端機。使用本機已安裝字型，若無則採用備用字型。", "Terminaux Rust uniquement. Polices locales avec repli.")}</p>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-font">{tr("Font", "字型", "Police")}</label>
      <select className="settings-select" id="rust-terminal-font" value={p.font} onChange={e => patch({font:e.target.value as Appearance["font"]})}>
        {Object.keys(fonts).map(font => <option key={font} value={font}>{font}</option>)}
      </select>
    </div>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-size">{tr("Font size", "字型大小", "Taille")}</label>
      <select className="settings-select" id="rust-terminal-size" value={p.fontSize ?? "auto"} onChange={e => patch({fontSize:e.target.value==="auto"?null:Number(e.target.value)})}>
        <option value="auto">{tr("Automatic", "自動", "Automatique")}</option>
        {Array.from({length:15},(_,i)=>i+10).map(size=><option key={size} value={size}>{size} px</option>)}
      </select>
    </div>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-line-height">{tr("Line height", "行高", "Interligne")}</label>
      <select className="settings-select" id="rust-terminal-line-height" value={p.lineHeight ?? "auto"} onChange={e=>patch({lineHeight:e.target.value==="auto"?null:Number(e.target.value)})}>
        <option value="auto">{tr("Automatic", "自動", "Automatique")}</option>
        {[1,1.15,1.2,1.4,1.6,1.8].map(height=><option key={height} value={height}>{height}</option>)}
      </select>
    </div>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-cursor">{tr("Cursor shape", "游標形狀", "Forme du curseur")}</label>
      <select className="settings-select" id="rust-terminal-cursor" value={p.cursorStyle} onChange={e=>patch({cursorStyle:e.target.value as Appearance["cursorStyle"]})}>
        <option value="bar">{tr("Bar", "直線", "Barre")}</option>
        <option value="block">{tr("Block", "方塊", "Bloc")}</option>
        <option value="underline">{tr("Underline", "底線", "Souligné")}</option>
      </select>
    </div>
    <label><input id="rust-terminal-blink" type="checkbox" checked={p.cursorBlink} onChange={e=>patch({cursorBlink:e.target.checked})}/> {tr("Blink cursor", "游標閃爍", "Curseur clignotant")}</label>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-scrollback">{tr("Scrollback lines", "歷史緩衝區行數", "Lignes d’historique")}</label>
      <select className="settings-select" id="rust-terminal-scrollback" value={p.scrollback} onChange={async e=>{
        const scrollback = Number(e.target.value);
        const current = readAppearance();
        if (scrollback < current.scrollback && !await confirm(tr("Reducing scrollback may permanently discard older terminal output. Continue?", "減少歷史緩衝區可能永久清除較早的終端機輸出，確定繼續？", "Réduire l’historique peut supprimer définitivement les anciennes sorties. Continuer ?"),{detail:String(current.scrollback)+" → "+scrollback,danger:true})) return;
        // Preserve the consent comparison against the latest stored value.
        if(readAppearance().scrollback!==current.scrollback)return;save({...readAppearance(),scrollback});
      }}>
        {[1000,5000,10000,20000].map(lines=><option key={lines} value={lines}>{lines}</option>)}
      </select>
      <p>{tr("Larger buffers use more memory. This is local display history, not a server log or shell history.", "較大的緩衝區會使用更多記憶體。這是本機顯示歷史，不是伺服器日誌或 Shell 指令歷史。", "Un tampon plus grand utilise plus de mémoire. Il ne s’agit pas d’un journal serveur.")}</p>
    </div>
    <div className="settings-field">
      <label><input id="rust-terminal-copy-selection" type="checkbox" checked={p.copyOnSelection}
        onChange={e=>patch({copyOnSelection:e.target.checked})}/> {tr("Copy selected text on mouse release", "滑鼠選取文字後自動複製", "Copier la sélection au relâchement de la souris")}</label>
      <p>{tr("Off by default. Selected terminal text may contain secrets and replaces the system clipboard. Clipboard access depends on browser permissions.", "預設關閉。選取的終端機文字可能包含機密，並會取代系統剪貼簿內容。是否能複製取決於瀏覽器權限。", "Désactivé par défaut. La sélection peut contenir des secrets et remplace le presse-papiers selon les permissions du navigateur.")}</p>
    </div>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-terminal-copy-shortcut">{tr("Copy shortcut mode", "複製快捷鍵模式", "Mode de raccourci de copie")}</label>
      <select className="settings-select" id="rust-terminal-copy-shortcut" value={p.copyShortcut}
        onChange={e=>patch({copyShortcut:e.target.value as Appearance["copyShortcut"]})}>
        <option value="selection">{tr("Copy with Ctrl+C when selected (default)", "選取時 Ctrl+C 複製（預設）", "Ctrl+C copie la sélection (défaut)")}</option>
        <option value="terminal">{tr("Ctrl+C interrupts; Ctrl+Shift+C copies", "Ctrl+C 中斷；Ctrl+Shift+C 複製", "Ctrl+C interrompt ; Ctrl+Maj+C copie")}</option>
      </select>
      <p>{tr("Cmd+C copies selected text in both modes. Paste uses the browser's native paste action.", "兩種模式皆支援 Cmd+C 複製選取文字。貼上使用瀏覽器原生貼上操作。", "Cmd+C copie la sélection dans les deux modes. Le collage utilise l’action native du navigateur.")}</p>
    </div>
    <div className="settings-field">
      <label><input id="rust-terminal-confirm-paste" type="checkbox" checked={p.confirmMultilinePaste}
        onChange={e=>patch({confirmMultilinePaste:e.target.checked})}/> {tr("Confirm paste containing line breaks", "貼上含換行內容前確認", "Confirmer le collage avec sauts de ligne")}</label>
      <p>{tr("On by default. Pasted line breaks may execute commands immediately. Review clipboard contents before confirming.", "預設開啟。貼上的換行可能立即執行指令，請先檢查剪貼簿內容。", "Activé par défaut. Les sauts de ligne peuvent exécuter des commandes. Vérifiez le presse-papiers avant de confirmer.")}</p>
    </div>
    <button type="button" className="settings-btn settings-btn-secondary" id="rust-terminal-reset" onClick={resetAppearance}>{tr("Reset appearance", "恢復預設外觀", "Réinitialiser")}</button>
    {failed && <p role="alert">{tr("Cannot save browser preferences.", "無法儲存瀏覽器偏好。", "Impossible d’enregistrer les préférences.")}</p>}
  </section>;
}
