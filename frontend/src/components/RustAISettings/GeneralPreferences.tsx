"use client";

import { useI18n, type Locale } from "@/lib/i18n";
import { useTheme, type ThemeMode } from "@/lib/theme";

export default function GeneralPreferences() {
  const { locale, setLocale } = useI18n();
  const { themeMode, setThemeMode } = useTheme();
  const tr = (en: string, zh: string, fr: string) => locale === "zh" ? zh : locale === "fr" ? fr : en;
  return <section data-rust-general-preferences>
    <h3>{tr("General preferences", "一般偏好設定", "Préférences générales")}</h3>
    <p>{tr("Language and appearance are saved in this browser and shared with the legacy workspace. No server settings are changed.",
      "語言與外觀儲存在此瀏覽器，並與舊版工作區共用，不會修改伺服器設定。",
      "La langue et l’apparence sont enregistrées dans ce navigateur et partagées avec l’ancien espace. Aucun réglage serveur n’est modifié.")}</p>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-pref-language">{tr("Language", "語言", "Langue")}</label>
      <select id="rust-pref-language" className="settings-select" value={locale}
        onChange={e => setLocale(e.target.value as Locale)}>
        <option value="en">English</option>
        <option value="zh">中文</option>
        <option value="fr">Français</option>
      </select>
    </div>
    <div className="settings-field">
      <label className="settings-label" htmlFor="rust-pref-theme">{tr("Theme", "主題", "Thème")}</label>
      <select id="rust-pref-theme" className="settings-select" value={themeMode}
        onChange={e => setThemeMode(e.target.value as ThemeMode)}>
        <option value="system">{tr("System", "跟隨系統", "Système")}</option>
        <option value="dark">{tr("Dark", "深色", "Sombre")}</option>
        <option value="light">{tr("Light", "淺色", "Clair")}</option>
      </select>
    </div>
  </section>;
}
