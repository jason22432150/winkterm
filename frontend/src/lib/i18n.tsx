"use client";

import { createContext, useContext, useState, useEffect, useCallback, ReactNode } from "react";

import zhTW from "./zh-TW.json";
import diagnostics from "./diagnostics.zh-TW.json";

export type Locale = "zh" | "zh-TW" | "en" | "fr";
export type LocalePreference = Locale | "system";

export function isLocale(value: unknown): value is Locale {
  return value === "zh" || value === "zh-TW" || value === "en" || value === "fr";
}

export function isLocalePreference(value: unknown): value is LocalePreference {
  return value === "system" || isLocale(value);
}

/** Resolve a saved language preference against the browser/OS language list. */
export function resolveLocale(preference: unknown, languages: readonly string[]): Locale {
  if (isLocale(preference)) return preference;
  for (const language of languages) {
    const parts = language.toLowerCase().replace(/_/g, "-").split("-");
    if (parts[0] === "zh") {
      if (parts.includes("hans")) return "zh";
      if (parts.includes("hant") || parts.some(part => ["tw", "hk", "mo"].includes(part))) return "zh-TW";
      return "zh";
    }
    if (parts[0] === "en") return "en";
    if (parts[0] === "fr") return "fr";
  }
  return "en";
}

function systemLanguages(): readonly string[] {
  if (typeof navigator === "undefined") return [];
  return navigator.languages?.length ? navigator.languages : [navigator.language || "en"];
}

export function readLocalePreference(): LocalePreference | null {
  try {
    const saved = localStorage.getItem("winkterm-language");
    return isLocalePreference(saved) ? saved : null;
  } catch { return null; }
}

export function currentLocale(): Locale {
  return resolveLocale(readLocalePreference(), systemLanguages());
}

export function localeTag(locale: Locale): string {
  return locale === "zh" ? "zh-CN" : locale;
}

const translations = {
  // === Layout ===
  "layout.terminal": { zh: "终端", en: "Terminal", fr: "Terminal" },
  "layout.aiAssistant": { zh: "AI 助手", en: "AI Assistant", fr: "Assistant IA" },
  "layout.chatShort": { zh: "对话", en: "Chat", fr: "Discussion" },
  "layout.sshConnections": { zh: "SSH 连接 / 文件传输", en: "SSH / File Transfer", fr: "SSH / Transfert de fichiers" },
  "layout.sshShort": { zh: "SSH", en: "SSH", fr: "SSH" },
  "layout.settings": { zh: "设置", en: "Settings", fr: "Paramètres" },
  "layout.navigation": { zh: "主导航", en: "Main navigation", fr: "Navigation principale" },
  "layout.single": { zh: "单分区", en: "Single", fr: "Simple" },
  "layout.horizontal": { zh: "左右双列", en: "Side by Side", fr: "Côte à côte" },
  "layout.vertical": { zh: "上下双行", en: "Top & Bottom", fr: "Haut et bas" },
  "layout.grid": { zh: "田字格 2x2", en: "Grid 2x2", fr: "Grille 2x2" },
  "layout.closeAiPanel": { zh: "关闭 AI 面板", en: "Close AI panel", fr: "Fermer le panneau IA" },

  // === TitleBar ===
  "titlebar.close": { zh: "关闭", en: "Close", fr: "Fermer" },
  "titlebar.minimize": { zh: "最小化", en: "Minimize", fr: "Réduire" },
  "titlebar.maximize": { zh: "最大化", en: "Maximize", fr: "Agrandir" },
  "titlebar.restore": { zh: "还原", en: "Restore", fr: "Restaurer" },

  // === TabBar ===
  "tabbar.close": { zh: "关闭", en: "Close", fr: "Fermer" },
  "tabbar.newTerminal": { zh: "新建终端", en: "New Terminal", fr: "Nouveau terminal" },
  "tabbar.localTerminal": { zh: "本地终端", en: "Local Terminal", fr: "Terminal local" },
  "tabbar.sshConnection": { zh: "SSH 连接", en: "SSH Connection", fr: "Connexion SSH" },
  "tabbar.switchTab": { zh: "切换标签页", en: "Switch tab", fr: "Changer d'onglet" },
  "tabbar.tabs": { zh: "标签页", en: "Tabs", fr: "Onglets" },

  // === Terminal (mobile keys) ===
  "terminal.mobileKeys": { zh: "终端操作键", en: "Terminal keys", fr: "Touches du terminal" },
  "terminal.moreKeys": { zh: "更多符号", en: "More symbols", fr: "Plus de symboles" },
  "terminal.keyUp": { zh: "上方向键", en: "Up arrow", fr: "Flèche haut" },
  "terminal.keyDown": { zh: "下方向键", en: "Down arrow", fr: "Flèche bas" },
  "terminal.keyLeft": { zh: "左方向键", en: "Left arrow", fr: "Flèche gauche" },
  "terminal.keyRight": { zh: "右方向键", en: "Right arrow", fr: "Flèche droite" },
  "terminal.keyTabAlt": { zh: "Tab", en: "Tab", fr: "Tab" },

  // === Settings ===
  "settings.title": { zh: "设置", en: "Settings", fr: "Paramètres" },
  "settings.navAiSetup": { zh: "AI 接入", en: "AI Setup", fr: "Configuration IA" },
  "settings.navModels": { zh: "模型", en: "Models", fr: "Modèles" },
  "settings.navAgentBehavior": { zh: "Agent 行为", en: "Agent Behavior", fr: "Comportement de l'agent" },
  "settings.navSecurity": { zh: "访问与安全", en: "Access & Security", fr: "Accès et sécurité" },
  "settings.navAppearance": { zh: "外观", en: "Appearance", fr: "Apparence" },
  "settings.navAbout": { zh: "关于与更新", en: "About & Updates", fr: "À propos et mises à jour" },
  "settings.providerCodex": { zh: "Codex 账号", en: "Codex Account", fr: "Compte Codex" },
  "settings.providerCursor": { zh: "Cursor", en: "Cursor", fr: "Cursor" },
  "settings.providerOpenAI": { zh: "OpenAI 兼容", en: "OpenAI Compatible", fr: "OpenAI Compatible" },
  "settings.providerAnthropic": { zh: "Anthropic", en: "Anthropic", fr: "Anthropic" },
  "settings.providerRecommended": { zh: "推荐", en: "Recommended", fr: "Recommandé" },
  "settings.providerAdvanced": { zh: "高级", en: "Advanced", fr: "Avancé" },
  "settings.aiStatusTitle": { zh: "连接状态", en: "Connection status", fr: "État de la connexion" },
  "settings.aiStatusNotConfigured": { zh: "尚未配置 AI 提供方", en: "AI provider not configured", fr: "Fournisseur IA non configuré" },
  "settings.aiStatusNeedsAuth": { zh: "需要登录或填写 API Key", en: "Login or API key required", fr: "Connexion ou clé API requise" },
  "settings.aiStatusTesting": { zh: "正在测试连接…", en: "Testing connection…", fr: "Test de connexion…" },
  "settings.aiStatusReady": { zh: "提供方可用", en: "Provider ready", fr: "Fournisseur prêt" },
  "settings.aiStatusError": { zh: "连接异常", en: "Connection error", fr: "Erreur de connexion" },
  "settings.testConnection": { zh: "测试连接", en: "Test connection", fr: "Tester la connexion" },
  "settings.modelsIntro": {
    zh: "在提供方配置完成后，拉取并选择要使用的模型。",
    en: "After configuring the provider, fetch and select models to use.",
    fr: "Après avoir configuré le fournisseur, récupérez et sélectionnez les modèles à utiliser.",
  },
  "settings.advanced": { zh: "高级", en: "Advanced", fr: "Avancé" },
  "settings.docListIntro": {
    zh: "管理 Agent 每轮遵循的指令与长期记忆。",
    en: "Manage instructions the agent follows each turn and long-term memory.",
    fr: "Gérez les instructions que l'agent suit à chaque tour et sa mémoire à long terme.",
  },
  "settings.editDoc": { zh: "编辑", en: "Edit", fr: "Modifier" },
  "settings.closeEditor": { zh: "返回列表", en: "Back to list", fr: "Retour à la liste" },
  "settings.regenerateTokenConfirm": {
    zh: "重新生成会使旧 Token 立即失效，外部 Agent 需更新配置。继续？",
    en: "Regenerating invalidates the old token immediately. External agents must update. Continue?",
    fr: "La régénération invalidera immédiatement l'ancien jeton. Les agents externes devront se mettre à jour. Continuer ?",
  },
  "settings.revealToken": { zh: "复制完整 Token", en: "Copy full token", fr: "Copier le jeton complet" },
  "settings.editToken": { zh: "手动编辑", en: "Edit manually", fr: "Modifier manuellement" },
  "settings.doneEditingToken": { zh: "完成编辑", en: "Done editing", fr: "Terminer la modification" },
  "settings.tokenManualEditHelp": {
    zh: "可粘贴已有 Token；留空并保存则关闭外部 Agent 接口。",
    en: "Paste an existing token. Save with empty to disable the external agent API.",
    fr: "Collez un jeton existant. Enregistrez vide pour désactiver l'API agent externe.",
  },
  "settings.aiSetupNeedModelHint": {
    zh: "流式测试需要至少一个模型。请先获取模型，再到「模型」分区选择并测试。",
    en: "Streaming test needs at least one model. Fetch models first, then pick one under Models.",
    fr: "Le test de streaming nécessite au moins un modèle. Récupérez d'abord les modèles, puis choisissez-en un sous Modèles.",
  },
  "settings.aiSetupCompleteAuthFirst": {
    zh: "请先完成提供方登录或填写 Base URL 与 API Key，再获取模型。",
    en: "Complete provider login or enter Base URL and API Key before fetching models.",
    fr: "Terminez d'abord la connexion du fournisseur ou saisissez l'URL de base et la clé API avant de récupérer les modèles.",
  },
  "settings.fetchModelsGoModels": { zh: "获取模型", en: "Fetch models", fr: "Récupérer les modèles" },
  "settings.goToModelsSection": { zh: "前往模型分区", en: "Go to Models", fr: "Aller à Modèles" },
  "settings.agentDocs": { zh: "AI 指令与记忆", en: "AI Instructions & Memory", fr: "Instructions IA et mémoire" },
  "settings.agentsMd": { zh: "操作指令 (agents.md)", en: "Instructions (agents.md)", fr: "Instructions (agents.md)" },
  "settings.agentsMdHelp": {
    zh: "AI 每轮都会遵循这里的自定义指令。",
    en: "The AI follows these custom instructions on every turn.",
    fr: "L'IA suit ces instructions personnalisées à chaque tour.",
  },
  "settings.memoryMd": { zh: "长期记忆 (memory.md)", en: "Long-term Memory (memory.md)", fr: "Mémoire à long terme (memory.md)" },
  "settings.memoryMdHelp": {
    zh: "AI 自动维护的记忆，你也可以手动编辑。",
    en: "Maintained automatically by the AI; you can also edit it manually.",
    fr: "Maintenue automatiquement par l'IA ; vous pouvez aussi la modifier manuellement.",
  },
  "settings.skills": { zh: "Skills", en: "Skills", fr: "Skills" },
  "settings.skillsHelp": {
    zh: "启用后，Agent 会先看到目录，需要时再读取完整 SKILL.md。",
    en: "When enabled, agents see the catalog first and read the full SKILL.md only when needed.",
    fr: "Une fois activées, les agents voient d'abord le catalogue et ne lisent le SKILL.md complet qu'en cas de besoin.",
  },
  "settings.addSkill": { zh: "新增 Skill", en: "Add Skill", fr: "Ajouter un skill" },
  "settings.skillEnabled": { zh: "启用", en: "Enabled", fr: "Activé" },
  "settings.skillInvalid": { zh: "无效", en: "Invalid", fr: "Invalide" },
  "settings.skillDeleteConfirm": { zh: "删除这个 Skill？", en: "Delete this skill?", fr: "Supprimer ce skill ?" },
  "settings.noSkills": { zh: "还没有 Skill", en: "No skills yet", fr: "Aucun skill pour le moment" },
  "settings.skillsLoadFailed": { zh: "无法加载 Skill 列表", en: "Failed to load skills", fr: "Échec du chargement des skills" },
  "settings.skillsRetry": { zh: "重试", en: "Retry", fr: "Réessayer" },
  "settings.mcp": { zh: "MCP", en: "MCP", fr: "MCP" },
  "settings.mcpHelp": {
    zh: "启用后，内置 Agent 可以直接调用这些外部工具。",
    en: "When enabled, the built-in agent can call these external tools directly.",
    fr: "Une fois activés, l'agent intégré peut appeler directement ces outils externes.",
  },
  "settings.addMcp": { zh: "新增 MCP", en: "Add MCP", fr: "Ajouter un MCP" },
  "settings.mcpLocal": { zh: "本机", en: "Local", fr: "Local" },
  "settings.mcpRemote": { zh: "远程", en: "Remote", fr: "Distant" },
  "settings.mcpEnabled": { zh: "启用", en: "Enabled", fr: "Activé" },
  "settings.mcpRequireApproval": { zh: "调用前先问我", en: "Ask me before each call", fr: "Me demander avant chaque appel" },
  "settings.mcpStatusConnected": { zh: "已连接", en: "Connected", fr: "Connecté" },
  "settings.mcpStatusNeedsLogin": { zh: "需要登录", en: "Login required", fr: "Connexion requise" },
  "settings.mcpStatusError": { zh: "错误", en: "Error", fr: "Erreur" },
  "settings.mcpStatusDisabled": { zh: "已停用", en: "Disabled", fr: "Désactivé" },
  "settings.mcpStatusConnecting": { zh: "连接中", en: "Connecting", fr: "Connexion en cours" },
  "settings.mcpToolCount": { zh: "{count} 个工具", en: "Tools: {count}", fr: "Outils : {count}" },
  "settings.mcpForm": { zh: "表单", en: "Form", fr: "Formulaire" },
  "settings.mcpInputMode": { zh: "输入方式", en: "Input method", fr: "Mode de saisie" },
  "settings.mcpPaste": { zh: "粘贴配置", en: "Paste configuration", fr: "Coller une configuration" },
  "settings.mcpPasteHelp": {
    zh: "支持单个 server 的 JSON，或包含 mcpServers 的 JSON。只有一个时会填入表单，有多个时会在确认后一次导入。",
    en: "Accepts JSON for one server or a JSON object with mcpServers. One server fills the form; several are imported together after you confirm.",
    fr: "Accepte le JSON d'un seul serveur ou un objet JSON contenant mcpServers. Un seul serveur remplit le formulaire ; plusieurs sont importés ensemble après confirmation.",
  },
  "settings.mcpPasteHelpEdit": {
    zh: "支持单个 server 的 JSON，或包含 mcpServers 的 JSON。只有一个时会填入表单，并保留当前名称。有多个时会在确认后一次新增，不会替换正在编辑的项目。",
    en: "Accepts JSON for one server or a JSON object with mcpServers. One server fills the form and keeps the current name. Several are added together after you confirm, without replacing the server being edited.",
    fr: "Accepte le JSON d'un seul serveur ou un objet JSON contenant mcpServers. Un seul serveur remplit le formulaire et conserve le nom actuel. Plusieurs sont ajoutés ensemble après confirmation, sans remplacer le serveur en cours d'édition.",
  },
  "settings.mcpParse": { zh: "读取配置", en: "Read configuration", fr: "Lire la configuration" },
  "settings.mcpImportConfirm": {
    zh: "要导入这 {count} 个 MCP 吗？{names}",
    en: "Import these {count} MCP servers? {names}",
    fr: "Importer ces {count} serveurs MCP ? {names}",
  },
  "settings.mcpName": { zh: "名称", en: "Name", fr: "Nom" },
  "settings.mcpNameHelp": {
    zh: "只能使用小写字母、数字和连字符，保存后不能更改。",
    en: "Use lowercase letters, digits and hyphens. The name cannot be changed after saving.",
    fr: "Utilisez des minuscules, des chiffres et des traits d'union. Le nom ne peut plus être modifié après l'enregistrement.",
  },
  "settings.mcpTransport": { zh: "类型", en: "Type", fr: "Type" },
  "settings.mcpCommand": { zh: "命令", en: "Command", fr: "Commande" },
  "settings.mcpArgs": { zh: "参数（每行一个）", en: "Arguments (one per line)", fr: "Arguments (un par ligne)" },
  "settings.mcpEnv": { zh: "环境变量", en: "Environment variables", fr: "Variables d'environnement" },
  "settings.mcpUrl": { zh: "URL", en: "URL", fr: "URL" },
  "settings.mcpHeaders": { zh: "Headers", en: "Headers", fr: "En-têtes" },
  "settings.mcpEntryName": { zh: "名称", en: "Name", fr: "Nom" },
  "settings.mcpEntryValue": { zh: "值", en: "Value", fr: "Valeur" },
  "settings.mcpAddEntry": { zh: "新增一项", en: "Add entry", fr: "Ajouter une entrée" },
  "settings.mcpRemoveEntry": { zh: "移除", en: "Remove", fr: "Retirer" },
  "settings.mcpSecretHelp": {
    zh: "已保存的值会以遮罩显示。保持不变或留空会沿用原值；要删除请移除该项。",
    en: "Saved values are masked. Leave one unchanged or blank to keep it; remove the entry to delete it.",
    fr: "Les valeurs enregistrées sont masquées. Laissez-les inchangées ou vides pour les conserver ; retirez l'entrée pour la supprimer.",
  },
  "settings.mcpInvalidEntries": {
    zh: "环境变量和 Headers 的每一项都需要名称，且名称不能重复。",
    en: "Every environment variable and header needs a name, and names must be unique.",
    fr: "Chaque variable d'environnement et chaque en-tête doit avoir un nom unique.",
  },
  "settings.mcpConnectWait": {
    zh: "正在保存并连接，可能需要约 20 秒。",
    en: "Saving and connecting. This can take about 20 seconds.",
    fr: "Enregistrement et connexion en cours. Cela peut prendre environ 20 secondes.",
  },
  "settings.mcpLogin": { zh: "登录", en: "Log in", fr: "Se connecter" },
  "settings.mcpLogout": { zh: "登出", en: "Log out", fr: "Se déconnecter" },
  "settings.mcpAuthUrl": { zh: "授权链接", en: "Authorization link", fr: "Lien d'autorisation" },
  "settings.mcpAuthUrlHelp": {
    zh: "在浏览器中打开此链接并完成授权，状态会自动更新。",
    en: "Open this link in your browser and approve access. The status updates automatically.",
    fr: "Ouvrez ce lien dans votre navigateur et autorisez l'accès. L'état se met à jour automatiquement.",
  },
  "settings.mcpCallback": { zh: "回调 URL", en: "Callback URL", fr: "URL de rappel" },
  "settings.mcpCallbackHelp": {
    zh: "如果授权后的页面打不开，请从浏览器地址栏复制完整 URL，粘贴到这里。",
    en: "If the page after approval does not load, copy the full URL from the browser address bar and paste it here.",
    fr: "Si la page ne se charge pas après l'autorisation, copiez l'URL complète depuis la barre d'adresse du navigateur et collez-la ici.",
  },
  "settings.mcpDeleteConfirm": {
    zh: "删除这个 MCP？保存的登录信息也会一并清除。",
    en: "Delete this MCP server? Its saved login is removed too.",
    fr: "Supprimer ce serveur MCP ? Sa connexion enregistrée sera aussi supprimée.",
  },
  "settings.mcpLogoutConfirm": {
    zh: "要登出这个 MCP 吗？",
    en: "Log out of this MCP server?",
    fr: "Se déconnecter de ce serveur MCP ?",
  },
  "settings.noMcp": { zh: "还没有 MCP", en: "No MCP servers yet", fr: "Aucun serveur MCP pour le moment" },
  "settings.mcpLoadFailed": { zh: "无法加载 MCP 列表", en: "Failed to load MCP servers", fr: "Échec du chargement des serveurs MCP" },
  "settings.mcpRetry": { zh: "重试", en: "Retry", fr: "Réessayer" },
  "settings.mcpRequestFailed": {
    zh: "MCP 操作失败，请确认后端正在运行后重试。",
    en: "The MCP request failed. Check that the backend is running and try again.",
    fr: "La requête MCP a échoué. Vérifiez que le backend est en cours d'exécution et réessayez.",
  },
  "settings.saveDoc": { zh: "保存", en: "Save", fr: "Enregistrer" },
  "settings.docSaved": { zh: "已保存", en: "Saved", fr: "Enregistré" },
  "settings.apiConfig": { zh: "API 配置", en: "API Configuration", fr: "Configuration API" },
  "settings.apiFormat": { zh: "API 格式", en: "API Format", fr: "Format API" },
  "settings.baseUrl": { zh: "Base URL", en: "Base URL", fr: "URL de base" },
  "settings.apiKey": { zh: "API Key", en: "API Key", fr: "Clé API" },
  "settings.codexLogin": { zh: "Codex 登录", en: "Codex Login", fr: "Connexion Codex" },
  "settings.codexLoggedIn": { zh: "已通过 ChatGPT 登录 Codex", en: "Logged in to Codex with ChatGPT", fr: "Connecté à Codex avec ChatGPT" },
  "settings.codexNotLoggedIn": { zh: "尚未登录 Codex", en: "Codex is not logged in", fr: "Non connecté à Codex" },
  "settings.codexCliLoggedInWinkTermNotAuthorized": {
    zh: "检测到本机 Codex CLI 已登录，但 WinkTerm 尚未单独授权。",
    en: "Local Codex CLI is logged in, but WinkTerm has not been authorized separately.",
    fr: "La CLI Codex locale est connectée, mais WinkTerm n'a pas encore été autorisé séparément.",
  },
  "settings.codexWaitingAuthorization": { zh: "等待浏览器授权完成", en: "Waiting for browser authorization", fr: "En attente de l'autorisation du navigateur" },
  "settings.codexStaleOAuth": {
    zh: "检测到上次未完成的授权，请重新点击「生成授权链接」（不会自动显示旧链接）。",
    en: "A previous authorization was not finished. Click \"Generate authorization link\" again (old links are not shown automatically).",
    fr: "Une autorisation précédente n'a pas été terminée. Cliquez à nouveau sur « Générer le lien d'autorisation » (les anciens liens ne s'affichent pas automatiquement).",
  },
  "settings.codexCheckStatus": { zh: "检查状态", en: "Check status", fr: "Vérifier l'état" },
  "settings.codexCheckingStatus": { zh: "正在验证 Token…", en: "Validating token…", fr: "Validation du jeton…" },
  "settings.codexTokenValid": { zh: "Token 有效，Codex 可用", en: "Token is valid and Codex is available", fr: "Le jeton est valide et Codex est disponible" },
  "settings.codexLoginButton": { zh: "生成授权链接", en: "Generate authorization link", fr: "Générer le lien d'autorisation" },
  "settings.codexLoggingIn": { zh: "正在生成链接...", en: "Generating link...", fr: "Génération du lien…" },
  "settings.codexLogoutButton": { zh: "登出 WinkTerm 授权", en: "Log out WinkTerm authorization", fr: "Déconnecter l'autorisation WinkTerm" },
  "settings.codexLoggingOut": { zh: "正在登出...", en: "Logging out...", fr: "Déconnexion…" },
  "settings.codexLogoutFailed": { zh: "WinkTerm Codex 授权登出失败", en: "Failed to log out WinkTerm Codex authorization", fr: "Échec de la déconnexion de l'autorisation Codex de WinkTerm" },
  "settings.codexLogoutConfirm": {
    zh: "确定要登出 WinkTerm 的 Codex 授权？这不会影响本机 Codex CLI 的登录状态。",
    en: "Log out of WinkTerm's Codex authorization? This will not affect the local Codex CLI login.",
    fr: "Se déconnecter de l'autorisation Codex de WinkTerm ? Cela n'affectera pas la connexion de la CLI Codex locale.",
  },
  "settings.codexOpenAuth": { zh: "如果没有自动打开，点击这里继续授权", en: "If the browser did not open, continue authorization here", fr: "Si le navigateur ne s'est pas ouvert, poursuivez l'autorisation ici" },
  "settings.codexAuthUrlLabel": { zh: "授权链接", en: "Authorization link", fr: "Lien d'autorisation" },
  "settings.codexAuthUrlHelp": {
    zh: "请复制下方链接到系统浏览器完成 OpenAI 授权（不会自动打开，避免与远程后端会话不一致）。",
    en: "Copy the link below into your system browser to authorize OpenAI (not opened automatically, so the session matches this backend).",
    fr: "Copiez le lien ci-dessous dans votre navigateur système pour autoriser OpenAI (non ouvert automatiquement, afin que la session corresponde à ce backend).",
  },
  "settings.codexAuthUrlHelpPending": {
    zh: "请先点击「生成授权链接」，下方将显示可复制的授权链接。",
    en: "Click \"Generate authorization link\" first; the copyable link will appear below.",
    fr: "Cliquez d'abord sur « Générer le lien d'autorisation » ; le lien copiable apparaîtra ci-dessous.",
  },
  "settings.codexCopyAuthUrl": { zh: "复制授权链接", en: "Copy authorization link", fr: "Copier le lien d'autorisation" },
  "settings.codexAuthUrlCopied": { zh: "授权链接已复制", en: "Authorization link copied", fr: "Lien d'autorisation copié" },
  "settings.codexOpenInBrowser": { zh: "在浏览器中打开", en: "Open in browser", fr: "Ouvrir dans le navigateur" },
  "settings.codexHelp": {
    zh: "Codex OAuth 使用 OpenAI 授权码 + PKCE。授权后使用 ChatGPT/Codex 额度，无需 API Key。WinkTerm 的 Token 单独保存在运行后端机器的 ~/.winkterm/codex_auth.json，不会改动本机 Codex CLI 登录。远程部署时浏览器会跳转到本机 localhost，请复制完整回调 URL 粘贴到下方。",
    en: "Codex OAuth uses OpenAI authorization code + PKCE. After authorization it uses your ChatGPT/Codex quota without an API key. WinkTerm stores its own token at ~/.winkterm/codex_auth.json on the backend machine and does not modify the local Codex CLI login. For remote deployments the browser redirects to localhost on your machine — paste the full callback URL below.",
    fr: "Codex OAuth utilise le code d'autorisation OpenAI + PKCE. Après autorisation, il utilise votre quota ChatGPT/Codex sans clé API. WinkTerm stocke son propre jeton dans ~/.winkterm/codex_auth.json sur la machine backend et ne modifie pas la connexion de la CLI Codex locale. Pour les déploiements distants, le navigateur redirige vers localhost sur votre machine — collez l'URL de rappel complète ci-dessous.",
  },
  "settings.codexClientVersion": { zh: "Codex 客户端版本", en: "Codex client version", fr: "Version du client Codex" },
  "settings.codexClientVersionHelp": {
    zh: "与 OpenAI Codex WebSocket 握手时上报的版本号（非 WinkTerm 应用版本）。留空则跟随本机 codex --version；找不到 CLI 时才使用内置默认。也可设置环境变量 WINKTERM_CODEX_CLIENT_VERSION。",
    en: "Version string sent to OpenAI Codex WebSocket (not the WinkTerm app version). Leave empty to follow local `codex --version`; the built-in default is used only when the CLI is missing. Or use env WINKTERM_CODEX_CLIENT_VERSION.",
    fr: "Chaîne de version envoyée au WebSocket Codex OpenAI (pas la version de l'app WinkTerm). Laissez vide pour suivre `codex --version` local ; la valeur par défaut n'est utilisée que si la CLI est absente. Ou utilisez la variable d'env WINKTERM_CODEX_CLIENT_VERSION.",
  },
  "settings.codexClientVersionEffective": {
    zh: "当前生效：{version}（来源：{source}）",
    en: "Effective: {version} (source: {source})",
    fr: "Effectif : {version} (source : {source})",
  },
  "settings.codexCallbackLabel": { zh: "回调 URL", en: "Callback URL", fr: "URL de rappel" },
  "settings.codexCallbackPlaceholder": {
    zh: "http://localhost:1455/auth/callback?code=...&state=...",
    en: "http://localhost:1455/auth/callback?code=...&state=...",
    fr: "http://localhost:1455/auth/callback?code=...&state=...",
  },
  "settings.codexCallbackHelp": {
    zh: "授权完成后，从浏览器地址栏复制完整 URL（即使页面打不开也没关系），粘贴到这里完成登录。",
    en: "After authorization, copy the full URL from your browser address bar (even if the page fails to load) and paste it here to finish login.",
    fr: "Après autorisation, copiez l'URL complète depuis la barre d'adresse de votre navigateur (même si la page ne se charge pas) et collez-la ici pour terminer la connexion.",
  },
  "settings.codexCallbackSubmit": { zh: "提交回调 URL", en: "Submit callback URL", fr: "Soumettre l'URL de rappel" },
  "settings.codexCallbackSubmitting": { zh: "正在完成登录...", en: "Completing login...", fr: "Finalisation de la connexion…" },
  "settings.codexCallbackFailed": { zh: "回调 URL 无效或已过期", en: "Invalid or expired callback URL", fr: "URL de rappel invalide ou expirée" },
  "settings.codexGenerateLinkFailed": {
    zh: "生成授权链接失败，请确认后端已启动并重试。",
    en: "Failed to generate the authorization link. Ensure the backend is running and try again.",
    fr: "Échec de la génération du lien d'autorisation. Assurez-vous que le backend est en cours d'exécution et réessayez.",
  },
  "settings.codexLinkReady": {
    zh: "授权链接已生成，请复制到浏览器打开。",
    en: "Authorization link ready — copy it and open in your browser.",
    fr: "Lien d'autorisation prêt — copiez-le et ouvrez-le dans votre navigateur.",
  },
  "settings.openaiHelp": {
    zh: "OpenAI 兼容 API 地址（Ollama、Groq、OpenRouter 等）。通常需要包含 /v1，末尾不要加 /",
    en: "OpenAI-compatible API base URL (Ollama, Groq, OpenRouter, etc.). Usually needs /v1, no trailing /",
    fr: "URL de base compatible OpenAI (Ollama, Groq, OpenRouter, etc.). Nécessite généralement /v1, sans / final",
  },
  "settings.anthropicHelp": {
    zh: "Anthropic API 地址（通常无需修改）。需要包含 /v1，末尾不要加 /",
    en: "Anthropic API base URL (usually no change needed). Needs /v1, no trailing /",
    fr: "URL de base Anthropic (généralement inchangée). Nécessite /v1, sans / final",
  },
  "settings.fetching": { zh: "获取中...", en: "Fetching...", fr: "Récupération…" },
  "settings.autoFetch": { zh: "自动获取模型", en: "Auto-fetch models", fr: "Récupération auto des modèles" },
  "settings.candidateModels": { zh: "候选模型", en: "Candidate Models", fr: "Modèles candidats" },
  "settings.selectAllModels": { zh: "全选", en: "Select all", fr: "Tout sélectionner" },
  "settings.unselectAllModels": { zh: "全不选", en: "Unselect all", fr: "Tout désélectionner" },
  "settings.testSelectedModels": { zh: "测试勾选", en: "Test selected", fr: "Tester la sélection" },
  "settings.addAvailableModels": { zh: "添加可用", en: "Add available", fr: "Ajouter les disponibles" },
  "settings.addSelectedModels": { zh: "添加勾选", en: "Add selected", fr: "Ajouter la sélection" },
  "settings.testModel": { zh: "测试", en: "Test", fr: "Tester" },
  "settings.clearModels": { zh: "清空已配置模型", en: "Clear configured models", fr: "Effacer les modèles configurés" },
  "settings.modelStatusUnknown": { zh: "未测", en: "Untested", fr: "Non testé" },
  "settings.modelStatusTesting": { zh: "测试中", en: "Testing", fr: "Test en cours" },
  "settings.modelStatusOk": { zh: "可用", en: "OK", fr: "OK" },
  "settings.modelStatusFailed": { zh: "失败", en: "Failed", fr: "Échec" },
  "settings.streamTest": { zh: "流式测试", en: "Stream test", fr: "Test de streaming" },
  "settings.streamTesting": { zh: "测试中...", en: "Testing...", fr: "Test en cours…" },
  "settings.streamTestNeedModel": {
    zh: "请先选择或添加模型后再测试",
    en: "Select or add a model before testing",
    fr: "Sélectionnez ou ajoutez un modèle avant de tester",
  },
  "settings.streamTestFailed": { zh: "流式测试失败", en: "Stream test failed", fr: "Échec du test de streaming" },
  "settings.streamTestSuccess": { zh: "流式连接正常", en: "Streaming OK", fr: "Streaming OK" },
  "settings.streamTestStop": { zh: "停止", en: "Stop", fr: "Arrêter" },
  "settings.noModelsReturned": {
    zh: "未返回模型列表，请检查 Base URL 和 API Key。",
    en: "No models returned. Check your Base URL and API Key.",
    fr: "Aucun modèle retourné. Vérifiez votre URL de base et votre clé API.",
  },
  "settings.codexCatalogImported": { zh: "模型已加入待保存列表；复选框仅用于手动测试。", en: "Models are added to the unsaved list; checkboxes are for manual tests only.", fr: "Modèles ajoutés à la liste non enregistrée ; les cases servent uniquement aux tests manuels." },
  "settings.codexCatalogPreviouslySaved": { zh: "此前保存，未出现在本次目录中", en: "Previously saved; not in this catalog", fr: "Enregistré précédemment, absent de ce catalogue" },
  "settings.codexModelInvalid": { zh: "Codex 模型 ID 无效，请从目录选择。", en: "Invalid Codex model ID. Choose from the catalog.", fr: "Identifiant de modèle Codex invalide. Choisissez dans le catalogue." },
  "settings.codexCatalogCli": { zh: "来源：本机 Codex CLI 模型目录。", en: "Source: installed Codex CLI catalog.", fr: "Source : catalogue du CLI Codex local." },
  "settings.codexCatalogCache": { zh: "来源：本机 Codex 缓存，可能不是最新数据。", en: "Source: local Codex cache; it may be out of date.", fr: "Source : cache Codex local, potentiellement ancien." },
  "settings.codexCatalogEntitlement": { zh: "目录不代表 WinkTerm 登录账户的模型权限；使用时由服务端验证。", en: "Catalog entries do not prove entitlement for the WinkTerm account; the provider validates access when used.", fr: "Le catalogue ne garantit pas les droits du compte WinkTerm ; le fournisseur vérifie l’accès lors de l’utilisation." },
  "settings.codexCatalogUnavailable": { zh: "无法读取 Codex 模型目录。请安装或更新本机 Codex CLI 后重试；既有模型保留。", en: "Codex catalog unavailable. Install or update the local Codex CLI and retry; existing models are preserved.", fr: "Catalogue Codex indisponible. Installez ou mettez à jour le CLI Codex local ; les modèles existants sont conservés." },
  "settings.cursorApiKey": { zh: "Cursor API Key", en: "Cursor API Key", fr: "Clé API Cursor" },
  "settings.cursorApiKeyHelp": {
    zh: "保存在本机 ~/.winkterm/config.json，不会写入 Cursor CLI 登录。保存后以遮罩显示；留空则保留原值。",
    en: "Saved in ~/.winkterm/config.json and does not change the Cursor CLI login. After saving it is masked; leave blank to keep the current key.",
    fr: "Enregistrée dans ~/.winkterm/config.json, sans modifier la connexion CLI Cursor. Après enregistrement elle est masquée ; laissez vide pour conserver la clé actuelle.",
  },
  "settings.cursorCliInstalled": { zh: "已安装 Cursor CLI：{version}", en: "Cursor CLI installed: {version}", fr: "CLI Cursor installé : {version}" },
  "settings.cursorCliMissing": { zh: "未检测到 Cursor CLI。请先安装 agent / cursor-agent。", en: "Cursor CLI was not found. Install agent / cursor-agent first.", fr: "CLI Cursor introuvable. Installez d'abord agent / cursor-agent." },
  "settings.cursorHasApiKey": { zh: "已保存 Cursor API Key", en: "Cursor API key is saved", fr: "La clé API Cursor est enregistrée" },
  "settings.cursorMissingApiKey": { zh: "尚未保存 Cursor API Key", en: "Cursor API key is missing", fr: "La clé API Cursor est manquante" },
  "settings.cursorCheckStatus": { zh: "检查状态", en: "Check status", fr: "Vérifier l'état" },
  "settings.cursorCheckingStatus": { zh: "正在检查 Cursor 状态…", en: "Checking Cursor status…", fr: "Vérification de l'état Cursor…" },
  "settings.cursorClearApiKey": { zh: "清除已保存的 Key", en: "Clear saved key", fr: "Effacer la clé enregistrée" },
  "settings.cursorClearing": { zh: "正在清除…", en: "Clearing…", fr: "Effacement…" },
  "settings.cursorClearFailed": { zh: "清除 Cursor API Key 失败", en: "Failed to clear the Cursor API key", fr: "Échec de l'effacement de la clé API Cursor" },
  "settings.cursorClearConfirm": { zh: "确定清除已保存的 Cursor API Key？这不会登出本机 Cursor CLI。", en: "Clear the saved Cursor API key? This does not log out the local Cursor CLI.", fr: "Effacer la clé API Cursor enregistrée ? Cela ne déconnecte pas le CLI Cursor local." },
  "settings.cursorLogin": { zh: "Cursor 登录", en: "Cursor login", fr: "Connexion Cursor" },
  "settings.cursorLoggedIn": { zh: "已使用本机 Cursor CLI 登录", en: "Logged in with the local Cursor CLI", fr: "Connecté avec le CLI Cursor local" },
  "settings.cursorNotLoggedIn": { zh: "尚未登录 Cursor CLI", en: "Cursor CLI is not logged in", fr: "Le CLI Cursor n'est pas connecté" },
  "settings.cursorLoginButton": { zh: "登录 Cursor", en: "Log in to Cursor", fr: "Connexion a Cursor" },
  "settings.cursorLoggingIn": { zh: "正在登录 Cursor…", en: "Logging in to Cursor…", fr: "Connexion a Cursor…" },
  "settings.cursorLoginFailed": { zh: "无法开始 Cursor 登录", en: "Could not start Cursor login", fr: "Impossible de demarrer la connexion Cursor" },
  "settings.cursorLogoutButton": { zh: "登出 Cursor CLI", en: "Log out of Cursor CLI", fr: "Deconnexion du CLI Cursor" },
  "settings.cursorLoggingOut": { zh: "正在登出…", en: "Logging out…", fr: "Deconnexion…" },
  "settings.cursorLogoutFailed": { zh: "Cursor CLI 登出失败", en: "Failed to log out of Cursor CLI", fr: "Echec de la deconnexion du CLI Cursor" },
  "settings.cursorLogoutConfirm": { zh: "确定登出本机 Cursor CLI？这会清除这台机器上的 Cursor 登录。", en: "Log out of the local Cursor CLI? This clears the Cursor login on this machine.", fr: "Se deconnecter du CLI Cursor local ? Cela efface la connexion Cursor sur cette machine." },
  "settings.cursorHelp": { zh: "对话走本机 agent acp，并沿用 agent login。工具仍使用 WinkTerm 的 PTY 与侧边栏审批。", en: "Chat uses local agent acp and reuses agent login. Tools still run through WinkTerm PTY and sidebar approval.", fr: "Le chat utilise agent acp local et reutilise agent login. Les outils passent toujours par le PTY WinkTerm." },
  "settings.cursorCatalogCli": { zh: "来源：本机 Cursor CLI 模型目录。", en: "Source: local Cursor CLI catalog.", fr: "Source : catalogue du CLI Cursor local." },
  "settings.cursorCatalogSdk": { zh: "来源：Cursor SDK 模型目录。", en: "Source: Cursor SDK catalog.", fr: "Source : catalogue du SDK Cursor." },
  "settings.cursorCatalogUnavailable": { zh: "无法读取 Cursor 模型目录。请安装 CLI 并登录后重试。", en: "Cursor catalog unavailable. Install the CLI, log in, then retry.", fr: "Catalogue Cursor indisponible. Installez le CLI, connectez-vous, puis reessayez." },
  "settings.cursorAuthUrlHelp": { zh: "在浏览器完成授权后，回到这里等待状态变成已登录。", en: "Finish authorization in the browser, then wait here until the status becomes logged in.", fr: "Terminez l'autorisation dans le navigateur, puis attendez que l'etat passe a connecte." },
  "settings.fetchFailed": { zh: "获取模型列表失败", en: "Failed to fetch model list", fr: "Échec de la récupération de la liste des modèles" },
  "settings.modelConfig": { zh: "模型配置", en: "Model Configuration", fr: "Configuration des modèles" },
  "settings.activeModel": { zh: "当前模型", en: "Active Model", fr: "Modèle actif" },
  "settings.selectModel": { zh: "选择模型", en: "Select a model", fr: "Sélectionner un modèle" },
  "settings.reasoningEffort": { zh: "推理强度", en: "Reasoning effort", fr: "Effort de raisonnement" },
  "settings.reasoningEffortHelp": {
    zh: "选项来自本机 Codex CLI 为当前模型提供的档位。留空时跟随 model_reasoning_effort；若不支持，则改用模型默认值。",
    en: "Choices come from the local Codex CLI catalog for the current model. When unset, follow model_reasoning_effort; if unsupported, use the model default.",
    fr: "Les choix viennent du catalogue CLI Codex local pour le modèle actuel. Si vide, suit model_reasoning_effort ; sinon, utilise la valeur par défaut du modèle.",
  },
  "settings.reasoningEffortLocked": {
    zh: "此模型不允许更改推理强度。",
    en: "This model does not allow changing reasoning effort.",
    fr: "Ce modèle n'autorise pas le changement d'effort de raisonnement.",
  },
  "settings.reasoning.none": { zh: "无", en: "None", fr: "Aucun" },
  "settings.reasoning.minimal": { zh: "最低", en: "Minimal", fr: "Minimal" },
  "settings.reasoning.low": { zh: "轻度", en: "Light", fr: "Léger" },
  "settings.reasoning.medium": { zh: "中", en: "Medium", fr: "Moyen" },
  "settings.reasoning.high": { zh: "高", en: "High", fr: "Élevé" },
  "settings.reasoning.xhigh": { zh: "极高", en: "Extra high", fr: "Très élevé" },
  "settings.reasoning.max": { zh: "最大", en: "Max", fr: "Max" },
  "settings.reasoning.ultra": { zh: "Ultra", en: "Ultra", fr: "Ultra" },
  "settings.reasoning.persistent": { zh: "持续", en: "Persistent", fr: "Persistant" },
  "settings.configuredModels": { zh: "已配置模型", en: "Configured Models", fr: "Modèles configurés" },
  "settings.noModels": { zh: "暂无模型", en: "No models configured", fr: "Aucun modèle configuré" },
  "settings.noModelsHint": {
    zh: '点击上方"自动获取模型"或手动添加',
    en: 'Click "Auto-fetch models" above or add one manually',
    fr: "Cliquez sur « Récupération auto des modèles » ci-dessus ou ajoutez-en un manuellement",
  },
  "settings.addManually": { zh: "手动添加模型", en: "Add Model Manually", fr: "Ajouter un modèle manuellement" },
  "settings.modelId": { zh: "模型 ID", en: "Model ID", fr: "ID du modèle" },
  "settings.displayName": { zh: "显示名称（可选）", en: "Display name (optional)", fr: "Nom d'affichage (optionnel)" },
  "settings.addModel": { zh: "添加模型", en: "Add model", fr: "Ajouter le modèle" },
  "settings.removeModel": { zh: "移除模型", en: "Remove model", fr: "Supprimer le modèle" },
  "settings.saved": { zh: "设置已保存", en: "Settings saved", fr: "Paramètres enregistrés" },
  "settings.saving": { zh: "保存中...", en: "Saving...", fr: "Enregistrement…" },
  "settings.save": { zh: "保存设置", en: "Save Settings", fr: "Enregistrer les paramètres" },
  "settings.language": { zh: "语言", en: "Language", fr: "Langue" },
  "settings.langZh": { zh: "中文", en: "Chinese", fr: "Chinois" },
  "settings.langEn": { zh: "English", en: "English", fr: "Anglais" },
  "settings.langFr": { zh: "法语", en: "French", fr: "Français" },
  "settings.agentAccess": { zh: "外部 Agent 接入", en: "External Agent Access", fr: "Accès agent externe" },
  "settings.agentApiToken": { zh: "接口鉴权 Token", en: "API Token", fr: "Jeton API" },
  "settings.agentApiTokenHelp": {
    zh: "外部 agent 调用接口所需的 token。留空则外部接口关闭。修改后需点击下方「保存设置」。",
    en: "Token required for external agent API calls. Leave empty to disable the API. Click \"Save Settings\" below after changes.",
    fr: "Jeton requis pour les appels API de l'agent externe. Laissez vide pour désactiver l'API. Cliquez sur « Enregistrer les paramètres » ci-dessous après modification.",
  },
  "settings.agentApiTokenGenerate": { zh: "随机生成", en: "Generate", fr: "Générer" },
  "settings.copy": { zh: "复制", en: "Copy", fr: "Copier" },
  "settings.copied": { zh: "已复制", en: "Copied", fr: "Copié" },
  "settings.agentAccessDesc": {
    zh: "复制下面的 prompt 发给你的外部 agent，它会按指引自助安装 WinkTerm 远程操作能力。",
    en: "Copy the prompt below and send it to your external agent; it will self-install WinkTerm remote-control capability.",
    fr: "Copiez l'invite ci-dessous et envoyez-la à votre agent externe ; il installera lui-même la capacité de contrôle à distance de WinkTerm.",
  },
  "settings.agentAccessPrompt": {
    zh: "根据下面的指导安装这个 skill：",
    en: "Install this skill by following the guide at: ",
    fr: "Installez cette compétence en suivant le guide à : ",
  },
  "settings.agentAccessOpen": { zh: "打开安装指导", en: "Open install guide", fr: "Ouvrir le guide d'installation" },
  "settings.agentAccessCopy": { zh: "复制 prompt", en: "Copy prompt", fr: "Copier l'invite" },
  "settings.agentAccessCopied": { zh: "已复制", en: "Copied", fr: "Copié" },

  // === VNC ===
  "vnc.connect": { zh: "VNC 连接", en: "VNC Connect", fr: "Connexion VNC" },
  "vnc.connectTo": { zh: "VNC 连接到 ", en: "VNC Connect to ", fr: "Connexion VNC à " },
  "vnc.port": { zh: "VNC 端口", en: "VNC Port", fr: "Port VNC" },
  "vnc.password": { zh: "VNC 密码", en: "VNC Password", fr: "Mot de passe VNC" },
  "vnc.passwordPlaceholder": { zh: "留空使用已保存", en: "Leave blank to use saved", fr: "Laissez vide pour utiliser celui enregistré" },
  "vnc.passwordPlaceholderNew": { zh: "VNC 密码", en: "VNC password", fr: "Mot de passe VNC" },
  "vnc.passwordPlaceholderEdit": { zh: "留空保持不变", en: "Leave blank to keep unchanged", fr: "Laissez vide pour conserver" },
  "vnc.save": { zh: "保存", en: "Save", fr: "Enregistrer" },
  "vnc.settings": { zh: "VNC", en: "VNC", fr: "VNC" },
  "vnc.connecting": { zh: "VNC 连接中...", en: "Connecting VNC...", fr: "Connexion VNC en cours…" },
  "vnc.disconnected": { zh: "VNC 已断开", en: "VNC Disconnected", fr: "VNC déconnecté" },
  "vnc.reconnect": { zh: "重新连接", en: "Reconnect", fr: "Se reconnecter" },
  "vnc.authFailed": { zh: "VNC 认证失败", en: "VNC authentication failed", fr: "Échec d'authentification VNC" },
  "vnc.passwordRequired": {
    zh: "需要 VNC 密码。请在 SSH 连接列表的 VNC 对话框中输入并保存密码后重试。",
    en: "VNC password required. Enter and save it in the SSH connection VNC dialog, then retry.",
    fr: "Mot de passe VNC requis. Saisissez-le et enregistrez-le dans la boîte de dialogue VNC de la connexion SSH, puis réessayez.",
  },
  "vnc.connectionFailed": { zh: "VNC 连接失败", en: "VNC connection failed", fr: "Échec de la connexion VNC" },
  "vnc.layoutNotReady": {
    zh: "VNC 视图尚未就绪，请稍后重试",
    en: "VNC view is not ready yet. Please retry shortly.",
    fr: "La vue VNC n'est pas encore prête. Veuillez réessayer bientôt.",
  },
  "vnc.tunnelFailed": {
    zh: "无法建立 SSH 隧道到 VNC 端口，请检查端口与远程 VNC 服务",
    en: "Failed to open SSH tunnel to the VNC port. Check the port and remote VNC service.",
    fr: "Impossible d'ouvrir le tunnel SSH vers le port VNC. Vérifiez le port et le service VNC distant.",
  },

  // === SSH ===
  "ssh.title": { zh: "SSH 连接", en: "SSH Connections", fr: "Connexions SSH" },
  "ssh.subtitle": { zh: "连接支持文件传输", en: "Connections support file transfer", fr: "Les connexions prennent en charge le transfert de fichiers" },
  "ssh.more": { zh: "更多", en: "More", fr: "Plus" },
  "ssh.newConnection": { zh: "新建连接", en: "New connection", fr: "Nouvelle connexion" },
  "ssh.fileTransfer": { zh: "文件传输", en: "File transfer", fr: "Transfert de fichiers" },
  "ssh.importConnections": { zh: "导入连接", en: "Import connections", fr: "Importer des connexions" },
  "ssh.noConnections": { zh: "暂无 SSH 连接", en: "No SSH connections", fr: "Aucune connexion SSH" },
  "ssh.noConnectionsHint": {
    zh: '点击"更多">"新建连接"添加',
    en: 'Click "More" > "New connection" to add one',
    fr: "Cliquez sur « Plus » > « Nouvelle connexion » pour en ajouter une",
  },
  "ssh.openFileTransfer": { zh: "打开文件传输", en: "Open file transfer", fr: "Ouvrir le transfert de fichiers" },
  "ssh.connect": { zh: "连接", en: "Connect", fr: "Connecter" },
  "ssh.edit": { zh: "编辑", en: "Edit", fr: "Modifier" },
  "ssh.delete": { zh: "删除", en: "Delete", fr: "Supprimer" },
  "ssh.editConnection": { zh: "编辑连接", en: "Edit Connection", fr: "Modifier la connexion" },
  "ssh.newConnectionTitle": { zh: "新建连接", en: "New Connection", fr: "Nouvelle connexion" },
  "ssh.close": { zh: "关闭", en: "Close", fr: "Fermer" },
  "ssh.name": { zh: "名称", en: "Name", fr: "Nom" },
  "ssh.namePlaceholder": { zh: "服务器名称（可选）", en: "Server name (optional)", fr: "Nom du serveur (optionnel)" },
  "ssh.host": { zh: "主机 *", en: "Host *", fr: "Hôte *" },
  "ssh.hostPlaceholder": { zh: "IP 或域名", en: "IP or domain", fr: "IP ou domaine" },
  "ssh.port": { zh: "端口", en: "Port", fr: "Port" },
  "ssh.username": { zh: "用户名 *", en: "Username *", fr: "Nom d'utilisateur *" },
  "ssh.usernamePlaceholder": { zh: "用户名", en: "Username", fr: "Nom d'utilisateur" },
  "ssh.authType": { zh: "认证方式", en: "Auth type", fr: "Type d'authentification" },
  "ssh.password": { zh: "密码", en: "Password", fr: "Mot de passe" },
  "ssh.key": { zh: "密钥", en: "Key", fr: "Clé" },
  "ssh.passwordPlaceholderEdit": { zh: "留空保持不变", en: "Leave blank to keep unchanged", fr: "Laissez vide pour conserver" },
  "ssh.showPassword": { zh: "显示密码", en: "Show password", fr: "Afficher le mot de passe" },
  "ssh.hidePassword": { zh: "隐藏密码", en: "Hide password", fr: "Masquer le mot de passe" },
  "ssh.privateKeyPath": { zh: "私钥路径", en: "Private key path", fr: "Chemin de la clé privée" },
  "ssh.privateKeyPlaceholder": { zh: "例如 ~/.ssh/id_rsa", en: "e.g. ~/.ssh/id_rsa", fr: "ex. ~/.ssh/id_rsa" },
  "ssh.color": { zh: "颜色", en: "Color", fr: "Couleur" },
  "ssh.save": { zh: "保存", en: "Save", fr: "Enregistrer" },
  "ssh.cancel": { zh: "取消", en: "Cancel", fr: "Annuler" },
  "ssh.importFailed": { zh: "导入失败，请检查文件格式。", en: "Import failed. Check the file format.", fr: "Échec de l'importation. Vérifiez le format du fichier." },
  "ssh.runbook": { zh: "运维手册", en: "Runbook", fr: "Runbook" },
  "ssh.runbookTitle": { zh: "运维手册", en: "Ops Runbook", fr: "Runbook Opérations" },
  "ssh.runbookPlaceholder": {
    zh: "记录该服务器的运维知识：服务部署、重启命令、注意事项……（支持 Markdown，AI 可读写）",
    en: "Server ops notes: deployment, restart commands, gotchas… (Markdown; the AI can read & edit)",
    fr: "Notes d'exploitation du serveur : déploiement, commandes de redémarrage, pièges… (Markdown ; l'IA peut lire et modifier)",
  },
  "ssh.runbookSaved": { zh: "已保存", en: "Saved", fr: "Enregistré" },
  "ssh.runbookSaveFailed": { zh: "保存失败", en: "Save failed", fr: "Échec de l'enregistrement" },

  // === AI Panel ===
  "ai.thinking": { zh: "思考中", en: "Thinking", fr: "Réflexion en cours" },
  "ai.connected": { zh: "已连接", en: "Connected", fr: "Connecté" },
  "ai.disconnected": { zh: "未连接", en: "Disconnected", fr: "Déconnecté" },
  "ai.reasoningEffort": { zh: "推理强度", en: "Reasoning effort", fr: "Effort de raisonnement" },
  "ai.chatMode": { zh: "Chat Mode", en: "Chat Mode", fr: "Mode Discussion" },
  "ai.craftMode": { zh: "Craft Mode", en: "Craft Mode", fr: "Mode Craft" },
  "ai.chatLabel": { zh: "Chat", en: "Chat", fr: "Discussion" },
  "ai.chatDesc": { zh: "General assistant for questions and advice", en: "General assistant for questions and advice", fr: "Assistant général pour questions et conseils" },
  "ai.craftLabel": { zh: "Craft", en: "Craft", fr: "Craft" },
  "ai.craftDesc": { zh: "Code writer with terminal access", en: "Code writer with terminal access", fr: "Rédacteur de code avec accès terminal" },
  "ai.askMode": { zh: "Ask Mode", en: "Ask Mode", fr: "Mode Demande" },
  "ai.askLabel": { zh: "Ask", en: "Ask", fr: "Demander" },
  "ai.askDesc": {
    zh: "Same tools as Craft, but every command needs your approval before it runs",
    en: "Same tools as Craft, but every command needs your approval before it runs",
    fr: "Mêmes outils que Craft, mais chaque commande nécessite votre approbation avant exécution",
  },
  "ai.approval.title": { zh: "需要确认：AI 请求执行工具", en: "Approval required: the AI wants to run a tool", fr: "Approbation requise : l'IA veut exécuter un outil" },
  "ai.approval.approve": { zh: "批准", en: "Approve", fr: "Approuver" },
  "ai.approval.deny": { zh: "拒绝", en: "Deny", fr: "Refuser" },
  "ai.placeholder": {
    zh: "输入消息... (Enter 发送, Shift+Enter 换行)",
    en: "Ask anything... (Enter to send, Shift+Enter for new line)",
    fr: "Posez votre question… (Entrée pour envoyer, Maj+Entrée pour nouvelle ligne)",
  },
  "ai.waitingConnection": { zh: "等待连接...", en: "Waiting for connection...", fr: "En attente de connexion…" },
  "ai.stop": { zh: "停止", en: "Stop", fr: "Arrêter" },
  "ai.send": { zh: "发送", en: "Send", fr: "Envoyer" },
  "ai.queue.interrupt": { zh: "打断当前回答并立即发送", en: "Interrupt and send now", fr: "Interrompre et envoyer maintenant" },
  "ai.queue.remove": { zh: "从队列中移除", en: "Remove from queue", fr: "Retirer de la file d'attente" },
  "ai.running": { zh: "执行中...", en: "Running...", fr: "Exécution en cours…" },
  "ai.connectionFailed": { zh: "连接失败", en: "Connection failed", fr: "Échec de la connexion" },
  "ai.history": { zh: "对话记录", en: "Conversations", fr: "Conversations" },
  "ai.openHistory": { zh: "打开对话记录", en: "Open conversations", fr: "Ouvrir les conversations" },
  "ai.closeHistory": { zh: "返回对话", en: "Back to chat", fr: "Retour à la discussion" },
  "ai.awaitingApproval": { zh: "等待确认", en: "Awaiting approval", fr: "Approbation requise" },
  "ai.messages": { zh: "条消息", en: "messages", fr: "messages" },
  "ai.deleteConversation": { zh: "删除对话", en: "Delete conversation", fr: "Supprimer la discussion" },
  "ai.historyLocked": { zh: "请等待当前回复完成，或返回并停止。", en: "Wait for the current reply, or return and stop it.", fr: "Attendez la réponse ou revenez pour l'arrêter." },
  "ai.conversation": { zh: "对话", en: "Chat", fr: "Discussion" },
  "ai.newConversation": { zh: "新建对话", en: "New conversation", fr: "Nouvelle discussion" },
  "ai.regenerateTitle": { zh: "重新生成标题", en: "Regenerate title", fr: "Régénérer le titre" },

  // === File Transfer ===
  "ft.title": { zh: "远程文件管理器", en: "Remote File Manager", fr: "Gestionnaire de fichiers distant" },
  "ft.close": { zh: "关闭", en: "Close", fr: "Fermer" },
  "ft.parentDir": { zh: "返回上级目录", en: "Go to parent directory", fr: "Aller au répertoire parent" },
  "ft.parent": { zh: "上级", en: "Parent", fr: "Parent" },
  "ft.refreshDir": { zh: "刷新目录", en: "Refresh directory", fr: "Actualiser le répertoire" },
  "ft.refresh": { zh: "刷新", en: "Refresh", fr: "Actualiser" },
  "ft.uploadHere": { zh: "上传到当前目录", en: "Upload to current directory", fr: "Téléverser vers le répertoire actuel" },
  "ft.upload": { zh: "上传", en: "Upload", fr: "Téléverser" },
  "ft.downloadSelected": { zh: "下载选中文件", en: "Download selected files", fr: "Télécharger les fichiers sélectionnés" },
  "ft.download": { zh: "下载", en: "Download", fr: "Télécharger" },
  "ft.deleteSelected": { zh: "删除选中项目", en: "Delete selected items", fr: "Supprimer les éléments sélectionnés" },
  "ft.delete": { zh: "删除", en: "Delete", fr: "Supprimer" },
  "ft.newFolder": { zh: "新建文件夹", en: "New Folder", fr: "Nouveau dossier" },
  "ft.saving": { zh: "保存中...", en: "Saving...", fr: "Enregistrement…" },
  "ft.save": { zh: "保存", en: "Save", fr: "Enregistrer" },
  "ft.currentLocation": { zh: "当前位置", en: "Current location", fr: "Emplacement actuel" },
  "ft.enterFolderName": { zh: "输入新文件夹名称", en: "Enter new folder name", fr: "Saisir le nom du nouveau dossier" },
  "ft.creating": { zh: "创建中...", en: "Creating...", fr: "Création…" },
  "ft.create": { zh: "创建", en: "Create", fr: "Créer" },
  "ft.cancel": { zh: "取消", en: "Cancel", fr: "Annuler" },
  "ft.confirmReplace": { zh: "确认替换文件", en: "Confirm file replacement", fr: "Confirmer le remplacement du fichier" },
  "ft.replaceHint": {
    zh: "以下文件在当前目录已存在，继续上传会覆盖远端同名文件。",
    en: "The following files already exist. Uploading will overwrite them.",
    fr: "Les fichiers suivants existent déjà. Le téléversement les écrasera.",
  },
  "ft.replaceAndUpload": { zh: "替换并上传", en: "Replace and upload", fr: "Remplacer et téléverser" },
  "ft.enterFolderNamePrompt": { zh: "请输入文件夹名称", en: "Please enter folder name", fr: "Veuillez saisir le nom du dossier" },
  "ft.folderNameNoSlash": { zh: "文件夹名称不能包含 /", en: "Folder name cannot contain /", fr: "Le nom du dossier ne peut pas contenir /" },
  "ft.confirmDelete": { zh: "确认删除", en: "Confirm deletion", fr: "Confirmer la suppression" },
  "ft.deleteHint": {
    zh: "删除后无法恢复，目录会递归删除其中的全部内容。",
    en: "Cannot be recovered. Directories are deleted recursively.",
    fr: "Irrécupérable. Les répertoires sont supprimés récursivement.",
  },
  "ft.folderCreated": { zh: "已创建文件夹", en: "Folder created", fr: "Dossier créé" },
  "ft.uploadCompleted": { zh: "上传完成", en: "Upload completed", fr: "Téléversement terminé" },
  "ft.savedTo": { zh: "已保存到", en: "Saved to", fr: "Enregistré dans" },
  "ft.downloaded": { zh: "已下载", en: "Downloaded", fr: "Téléchargé" },
  "ft.startedDownloading": { zh: "已开始下载", en: "Started downloading", fr: "Téléchargement commencé" },
  "ft.deleted": { zh: "已删除", en: "Deleted", fr: "Supprimé" },
  "ft.saved": { zh: "已保存", en: "Saved", fr: "Enregistré" },
  "ft.multipleSelected": { zh: "已选择多个项目", en: "Multiple items selected", fr: "Plusieurs éléments sélectionnés" },
  "ft.multipleSelectedHint": {
    zh: "可批量下载或删除。文本预览和编辑仅在单选文件时可用。",
    en: "Batch download/delete available. Preview and edit only for single file selection.",
    fr: "Téléchargement/suppression en lot disponibles. Aperçu et édition uniquement pour un seul fichier sélectionné.",
  },
  "ft.selectFileHint": { zh: "选择一个文件查看详情", en: "Select a file to view details", fr: "Sélectionnez un fichier pour voir les détails" },
  "ft.selectFileDesc": {
    zh: "支持 Ctrl/Shift 多选，文本文件会在这里直接预览和编辑。",
    en: "Ctrl/Shift multi-select supported. Text files can be previewed and edited here.",
    fr: "Multi-sélection Ctrl/Shift prise en charge. Les fichiers texte peuvent être prévisualisés et modifiés ici.",
  },
  "ft.folderSelected": { zh: "当前选中的是文件夹", en: "A folder is selected", fr: "Un dossier est sélectionné" },
  "ft.folderSelectedDesc": {
    zh: "双击进入目录，或拖拽文件到左侧列表上传到这个目录。",
    en: "Double-click to enter, or drag files to the list to upload to this folder.",
    fr: "Double-cliquez pour entrer, ou glissez des fichiers vers la liste pour les téléverser dans ce dossier.",
  },
  "ft.loadingText": { zh: "正在载入文本内容...", en: "Loading text content...", fr: "Chargement du contenu texte…" },
  "ft.cannotEditOnline": { zh: "无法在线编辑", en: "Cannot edit online", fr: "Impossible de modifier en ligne" },
  "ft.previewFailed": { zh: "预览失败", en: "Preview failed", fr: "Échec de l'aperçu" },
  "ft.colName": { zh: "名称", en: "Name", fr: "Nom" },
  "ft.colModified": { zh: "修改时间", en: "Modified", fr: "Modifié le" },
  "ft.colSize": { zh: "大小", en: "Size", fr: "Taille" },
  "ft.colPermissions": { zh: "权限", en: "Permissions", fr: "Permissions" },
  "ft.readingDir": { zh: "正在读取远端目录...", en: "Reading remote directory...", fr: "Lecture du répertoire distant…" },
  "ft.emptyDir": { zh: "当前目录为空", en: "Current directory is empty", fr: "Le répertoire actuel est vide" },
  "ft.dragUpload": { zh: "拖拽文件到这里上传", en: "Drag files here to upload", fr: "Glissez des fichiers ici pour téléverser" },
  "ft.previewAndEdit": { zh: "预览与编辑", en: "Preview & Edit", fr: "Aperçu et édition" },
  "ft.itemsSelected": { zh: "项已选", en: "selected", fr: "sélectionné(s)" },
  "ft.noFileSelected": { zh: "未选择文件", en: "No files selected", fr: "Aucun fichier sélectionné" },
  "ft.unsaved": { zh: "未保存", en: "Unsaved", fr: "Non enregistré" },
  "ft.type": { zh: "类型", en: "Type", fr: "Type" },
  "ft.size": { zh: "大小", en: "Size", fr: "Taille" },
  "ft.path": { zh: "路径", en: "Path", fr: "Chemin" },
  "ft.multiple": { zh: "多选", en: "Multiple", fr: "Multiple" },
  "ft.directory": { zh: "目录", en: "Directory", fr: "Répertoire" },
  "ft.file": { zh: "文件", en: "File", fr: "Fichier" },
  "ft.items": { zh: "个项目", en: "items", fr: "éléments" },
  "ft.folder": { zh: "文件夹", en: "Folder", fr: "Dossier" },
  "ft.transferFailed": { zh: "文件传输失败", en: "File transfer failed", fr: "Échec du transfert de fichiers" },
  "ft.filesUploaded": { zh: "个文件上传", en: "files uploaded", fr: "fichiers téléversés" },
  "ft.filesDownloaded": { zh: "个文件", en: "files", fr: "fichiers" },
  "ft.encoding": { zh: "编码", en: "Encoding", fr: "Encodage" },
  "ft.textSize": { zh: "文本大小", en: "Text size", fr: "Taille du texte" },

  // === Auth Gate ===
  "auth.setupTitle": { zh: "设置访问密钥", en: "Set Access Key", fr: "Définir la clé d'accès" },
  "auth.setupDesc": {
    zh: "首次远程访问需设置一个访问密钥。之后所有远程访问都需要此密钥。",
    en: "First-time remote access requires setting an access key. All future remote access will need this key.",
    fr: "Le premier accès distant nécessite la définition d'une clé d'accès. Tous les accès distants futurs nécessiteront cette clé.",
  },
  "auth.loginTitle": { zh: "需要访问密钥", en: "Access Key Required", fr: "Clé d'accès requise" },
  "auth.loginDesc": {
    zh: "此 WinkTerm 已开启远程访问鉴权，请输入访问密钥。",
    en: "This WinkTerm requires authentication for remote access. Enter the access key.",
    fr: "Ce WinkTerm nécessite une authentification pour l'accès distant. Saisissez la clé d'accès.",
  },
  "auth.keyLabel": { zh: "访问密钥", en: "Access Key", fr: "Clé d'accès" },
  "auth.keyPlaceholder": { zh: "至少 4 个字符", en: "At least 4 characters", fr: "Au moins 4 caractères" },
  "auth.confirmLabel": { zh: "确认密钥", en: "Confirm Key", fr: "Confirmer la clé" },
  "auth.confirmPlaceholder": { zh: "再次输入密钥", en: "Re-enter the key", fr: "Ressaisissez la clé" },
  "auth.submitSetup": { zh: "设置并进入", en: "Set and Continue", fr: "Définir et continuer" },
  "auth.submitLogin": { zh: "进入", en: "Continue", fr: "Continuer" },
  "auth.errKeyShort": { zh: "密钥至少 4 个字符", en: "Key must be at least 4 characters", fr: "La clé doit contenir au moins 4 caractères" },
  "auth.errMismatch": { zh: "两次输入的密钥不一致", en: "The keys do not match", fr: "Les clés ne correspondent pas" },
  "auth.errWrongKey": { zh: "访问密钥错误", en: "Incorrect access key", fr: "Clé d'accès incorrecte" },
  "auth.errNetwork": { zh: "无法连接到服务", en: "Cannot connect to the server", fr: "Impossible de se connecter au serveur" },
  "auth.retry": { zh: "重试", en: "Retry", fr: "Réessayer" },
  "auth.serverTitle": { zh: "连接服务器", en: "Connect to Server", fr: "Se connecter au serveur" },
  "auth.serverDesc": {
    zh: "输入 WinkTerm 后端地址（建议使用 https/wss）。",
    en: "Enter the WinkTerm backend address (https/wss recommended).",
    fr: "Saisissez l'adresse backend WinkTerm (https/wss recommandé).",
  },
  "auth.serverLabel": { zh: "服务器地址", en: "Server URL", fr: "URL du serveur" },
  "auth.serverPlaceholder": { zh: "https://host:8000", en: "https://host:8000", fr: "https://hote:8000" },
  "auth.submitServer": { zh: "连接", en: "Connect", fr: "Se connecter" },
  "auth.changeServer": { zh: "更换服务器", en: "Change Server", fr: "Changer de serveur" },
  "auth.errBadUrl": { zh: "请输入有效的服务器地址", en: "Enter a valid server URL", fr: "Veuillez saisir une URL de serveur valide" },

  // === Settings: Web Access ===
  "settings.webAccess": { zh: "Web 远程访问", en: "Web Remote Access", fr: "Accès Web distant" },
  "settings.webAccessKey": { zh: "访问密钥", en: "Access Key", fr: "Clé d'accès" },
  "settings.webAccessKeyHelp": {
    zh: "远程浏览器访问所需的密钥。本机桌面客户端始终免鉴权。未设置时，首次远程访问会要求设置密钥。修改后需点击下方「保存设置」。",
    en: "Key required for remote browser access. The local desktop client never needs it. When unset, the first remote visit will prompt to set one. Click \"Save Settings\" below after changes.",
    fr: "Clé requise pour l'accès distant via navigateur. Le client de bureau local n'en a jamais besoin. Lorsqu'elle n'est pas définie, la première visite distante invite à en définir une. Cliquez sur « Enregistrer les paramètres » ci-dessous après modification.",
  },
  "settings.appearance": { zh: "外观", en: "Appearance", fr: "Apparence" },
  "settings.terminalFont": { zh: "终端字体", en: "Terminal font", fr: "Police du terminal" },
  "settings.terminalFontAuto": { zh: "自动（优先 Nerd Font）", en: "Automatic (prefer Nerd Font)", fr: "Automatique (Nerd Font en priorité)" },
  "settings.terminalFontHelp": { zh: "选择已安装字体。Nerd Font 可显示 Powerline 和提示符图标；更改即时应用于所有终端。", en: "Choose an installed font. Nerd Font supports Powerline and prompt icons; changes apply to all terminals immediately.", fr: "Choisissez une police installée. Nerd Font affiche Powerline et les icônes ; le changement est immédiat." },
  "settings.terminalFontCustom": { zh: "输入其他字体名称", en: "Enter another font family", fr: "Saisir une autre police" },
  "settings.terminalFontApply": { zh: "应用", en: "Apply", fr: "Appliquer" },
  "settings.terminalFontSize": { zh: "终端字号", en: "Terminal font size", fr: "Taille de la police du terminal" },
  "settings.terminalFontAutoSize": { zh: "自动（桌面 14 / 手机 11）", en: "Automatic (desktop 14 / mobile 11)", fr: "Automatique (ordinateur 14 / mobile 11)" },
  "settings.terminalFontPreview": { zh: "字体预览", en: "Font preview", fr: "Aperçu de la police" },
  "settings.modernVisualStyle": { zh: "新版界面", en: "Modern interface", fr: "Interface moderne" },
  "settings.modernVisualStyleHelp": { zh: "开启新版外观，关闭恢复经典界面。切换不影响终端和对话。", en: "Enable modern styling or return to Classic. Terminal sessions and chats stay open.", fr: "Activez le style moderne ou revenez au style classique. Les terminaux et discussions restent ouverts." },
  "settings.visualAnimations": { zh: "动态视觉效果", en: "Animated visual effects", fr: "Effets visuels animés" },
  "settings.previewWave": { zh: "预览波纹", en: "Preview wave", fr: "Aperçu de l’onde" },
  "settings.theme": { zh: "主题", en: "Theme", fr: "Thème" },
  "settings.themeSystem": { zh: "跟随系统", en: "System", fr: "Système" },
  "settings.themeDark": { zh: "深色", en: "Dark", fr: "Sombre" },
  "settings.themeLight": { zh: "浅色", en: "Light", fr: "Clair" },
  "settings.exportConfig": { zh: "导出配置文件", en: "Export Config", fr: "Exporter la config" },
  "settings.exportConfigHelp": {
    zh: "下载包含所有配置（含密钥明文）的 JSON 文件，请妥善保管。",
    en: "Download a JSON file with all settings including plaintext secrets. Keep it safe.",
    fr: "Téléchargez un fichier JSON avec tous les paramètres, y compris les secrets en clair. Conservez-le en lieu sûr.",
  },
  "settings.about": { zh: "关于", en: "About", fr: "À propos" },
  "settings.version": { zh: "当前版本", en: "Current Version", fr: "Version actuelle" },
  "settings.checkUpdate": { zh: "检查更新", en: "Check for Updates", fr: "Vérifier les mises à jour" },
  "settings.checkingUpdate": { zh: "检查中...", en: "Checking...", fr: "Vérification…" },
  "settings.updateAvailable": { zh: "发现新版本", en: "New version available", fr: "Nouvelle version disponible" },
  "settings.noUpdate": { zh: "当前已是最新版本", en: "You are up to date", fr: "Vous êtes à jour" },
  "settings.installUpdate": { zh: "下载并打开安装包", en: "Download and Open Installer", fr: "Télécharger et ouvrir l'installateur" },
  "settings.downloadingUpdate": { zh: "下载中...", en: "Downloading...", fr: "Téléchargement…" },
  "settings.viewRelease": { zh: "查看发布页", en: "View Release", fr: "Voir la release" },
  "settings.skipUpdateVersion": { zh: "跳过当前版本", en: "Skip This Version", fr: "Ignorer cette version" },
  "settings.githubProject": { zh: "GitHub 项目", en: "GitHub Repository", fr: "Dépôt GitHub" },
  "settings.githubProjectHelp": {
    zh: "查看源码、提交 Issue 或获取最新版本。",
    en: "View source code, report issues, or get the latest release.",
    fr: "Voir le code source, signaler des problèmes ou obtenir la dernière release.",
  },

  // === Update Prompt ===
  "update.available": { zh: "发现新版本", en: "Update available", fr: "Mise à jour disponible" },
  "update.install": { zh: "一键更新", en: "Update", fr: "Mettre à jour" },
  "update.downloading": { zh: "下载中...", en: "Downloading...", fr: "Téléchargement…" },
  "update.viewRelease": { zh: "查看发布页", en: "View Release", fr: "Voir la release" },
  "update.skipVersion": { zh: "跳过此版本", en: "Skip", fr: "Ignorer" },
  "update.dismiss": { zh: "忽略本次更新提示", en: "Dismiss update prompt", fr: "Ignorer l'invite de mise à jour" },

  // === Toast (global transient feedback) ===
  "toast.undo": { zh: "撤销", en: "Undo", fr: "Annuler" },
  "toast.copied": { zh: "已复制", en: "Copied", fr: "Copié" },
  "toast.settingsSaved": { zh: "设置已保存", en: "Settings saved", fr: "Paramètres enregistrés" },
  "toast.settingsSaveFailed": { zh: "保存失败", en: "Failed to save settings", fr: "Échec de l'enregistrement des paramètres" },
  "toast.agentsMdSaved": { zh: "agents.md 已保存", en: "agents.md saved", fr: "agents.md enregistré" },
  "toast.memoryMdSaved": { zh: "memory.md 已保存", en: "memory.md saved", fr: "memory.md enregistré" },
  "toast.skillSaved": { zh: "Skill 已保存", en: "Skill saved", fr: "Skill enregistré" },
  "toast.skillDeleted": { zh: "Skill 已删除", en: "Skill deleted", fr: "Skill supprimé" },
  "toast.mcpSaved": { zh: "MCP 已保存", en: "MCP saved", fr: "MCP enregistré" },
  "toast.mcpDeleted": { zh: "MCP 已删除", en: "MCP deleted", fr: "MCP supprimé" },
  "toast.sshDeleted": { zh: "连接已删除", en: "Connection deleted", fr: "Connexion supprimée" },
  "toast.sshDeleteFailed": { zh: "删除失败", en: "Failed to delete connection", fr: "Échec de la suppression de la connexion" },
  "toast.sshRestored": { zh: "连接已恢复", en: "Connection restored", fr: "Connexion restaurée" },
  "toast.sshRestoreFailed": { zh: "恢复失败", en: "Failed to restore connection", fr: "Échec de la restauration de la connexion" },
  "toast.importFailed": { zh: "导入失败", en: "Import failed", fr: "Échec de l'importation" },
  "toast.terminalDisconnected": {
    zh: "终端连接已断开且无法恢复，请重新打开该终端",
    en: "Terminal connection lost and could not be recovered. Please reopen the terminal.",
    fr: "Connexion du terminal perdue et non récupérable. Veuillez rouvrir le terminal.",
  },
  "toast.sessionStreamDisconnected": {
    zh: "会话更新已断开，正在重连…",
    en: "Session updates disconnected, reconnecting…",
    fr: "Mises à jour de session déconnectées, reconnexion…",
  },
  "toast.sessionStreamFailed": {
    zh: "会话实时更新不可用",
    en: "Live session updates unavailable",
    fr: "Mises à jour de session en direct indisponibles",
  },
} as const;

type TranslationKey = keyof typeof translations;
const traditionalTranslations: Record<TranslationKey, string> = zhTW;

export function translate(key: TranslationKey, locale: Locale): string {
  const entry = translations[key];
  if (!entry) return key;
  return locale === "zh-TW" ? traditionalTranslations[key] : entry[locale] || entry.en || key;
}

/** Localize only known application diagnostics, never user text, paths, or model output. */
export function localizeDiagnostic(message: string, locale: Locale, depth = 0): string {
  if (typeof message !== "string") return locale === "zh-TW" ? "發生錯誤" : "An error occurred";
  if (locale !== "zh-TW") return message;
  const exact: Record<string, string> = diagnostics.exact;
  if (Object.prototype.hasOwnProperty.call(exact, message)) return exact[message];
  const busy = /^会话 (.+) 已有生成进行中,请等待完成$/.exec(message);
  if (busy) return `工作階段 ${busy[1]} 正在產生回覆，請等待完成`;
  const oauthSuffix = " 授权码可能已被本机 localhost 回调用过。请先点「检查状态」；若仍未登录，再点「生成授权链接」重新授权并粘贴新的回调 URL。";
  if (message.endsWith(oauthSuffix)) {
    return message.slice(0, -oauthSuffix.length) + " 授權碼可能已被本機 localhost 回呼使用過。請先點選「檢查狀態」；若仍未登入，再點選「產生授權連結」重新授權並貼上新的回呼 URL。";
  }
  for (const [source, translated] of Object.entries(diagnostics.prefix)) {
    if (!message.startsWith(source)) continue;
    const remainder = message.slice(source.length);
    // Only these wrappers carry nested diagnostics; other suffixes are opaque paths/IDs.
    const nested = source === "创建终端失败: " || source === "工具执行错误: " || source === "SSH 连接失败：";
    return translated + (nested && depth < 8 ? localizeDiagnostic(remainder, locale, depth + 1) : remainder);
  }
  return message;
}

interface I18nContextType {
  locale: Locale;
  preference: LocalePreference;
  setLocale: (locale: LocalePreference) => void;
  t: (key: TranslationKey) => string;
}

const I18nContext = createContext<I18nContextType>({
  locale: "en",
  preference: "system",
  setLocale: () => {},
  t: (key) => key,
});

export function I18nProvider({ children }: { children: ReactNode }) {
  const [locale, setLocaleState] = useState<Locale>("en");
  const [preference, setPreference] = useState<LocalePreference>("system");

  const applyLocale = useCallback((selected: LocalePreference) => {
    const resolved = resolveLocale(selected, systemLanguages());
    setPreference(selected);
    setLocaleState(resolved);
    document.documentElement.lang = localeTag(resolved);
  }, []);

  useEffect(() => {
    applyLocale(readLocalePreference() ?? "system");
  }, [applyLocale]);

  useEffect(() => {
    if (preference !== "system") return;
    const sync = () => applyLocale("system");
    window.addEventListener("languagechange", sync);
    return () => window.removeEventListener("languagechange", sync);
  }, [applyLocale, preference]);

  const setLocale = useCallback((selected: LocalePreference) => {
    try { localStorage.setItem("winkterm-language", selected); } catch { /* unavailable storage */ }
    applyLocale(selected);
  }, [applyLocale]);

  const t = useCallback(
    (key: TranslationKey): string => {
      return translate(key, locale);
    },
    [locale]
  );

  return (
    <I18nContext.Provider value={{ locale, preference, setLocale, t }}>
      {children}
    </I18nContext.Provider>
  );
}

export function useI18n() {
  return useContext(I18nContext);
}
