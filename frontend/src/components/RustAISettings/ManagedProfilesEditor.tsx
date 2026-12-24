"use client";

import { useState } from "react";

export type ManagedProfile = {
  provider: string;
  model: string;
  base_url: string;
  default: boolean;
  api_key_vault_id: string | null;
};
export type ManagedRegistry = { revision: number; profiles: ManagedProfile[] };

type Draft = ManagedProfile & { rowId: number; useKey: boolean };
const sameBinding = (a: ManagedProfile, b: ManagedProfile) =>
  a.provider === b.provider && a.model === b.model && a.base_url === b.base_url;

export default function ManagedProfilesEditor({ registry, busy, zh, onSave }: {
  registry: ManagedRegistry; busy: boolean; zh: boolean; onSave: (profiles: ManagedProfile[]) => void;
}) {
  const tr = (en: string, tw: string) => zh ? tw : en;
  const [draft, setDraft] = useState<Draft[]>(() => registry.profiles.map((p, i) => ({
    ...p, rowId: i, useKey: !!p.api_key_vault_id,
  })));
  const [nextId, setNextId] = useState(registry.profiles.length);
  const [error, setError] = useState("");
  const [dirty, setDirty] = useState(false);

  function update(rowId: number, patch: Partial<Draft>) {
    setDirty(true);
    setError("");
    setDraft(rows => rows.map(row => row.rowId === rowId ? { ...row, ...patch } : row));
  }

  function add() {
    if (draft.length >= 16) return;
    setDraft(rows => [...rows, { rowId: nextId, provider: "openai", model: "", base_url: "",
      default: rows.length === 0, api_key_vault_id: null, useKey: true }]);
    setNextId(id => id + 1);
    setDirty(true);
    setError("");
  }

  function submit() {
    setError("");
    if (draft.length && draft.filter(p => p.default).length !== 1) {
      setError(tr("Select exactly one default model.", "請選擇一個預設模型。"));
      return;
    }
    const pairs = new Set<string>();
    try {
      const profiles: ManagedProfile[] = draft.map(row => {
        if (!row.model.trim() || row.model.trim() !== row.model ||
            new TextEncoder().encode(row.model).length > 160 || /[\x00-\x1f\x7f]/.test(row.model)) throw Error("model");
        const url = new URL(row.base_url);
        if (!["https:", "http:"].includes(url.protocol) || !url.hostname || url.username || url.password ||
            url.search || url.hash || row.base_url.includes("?") || row.base_url.includes("#") ||
            row.base_url.includes("\\") || row.base_url.trim() !== row.base_url ||
            /[\x00-\x1f\x7f]/.test(row.base_url) || new TextEncoder().encode(row.base_url).length > 2048) throw Error("endpoint");
        if (row.useKey && url.protocol !== "https:" && !["127.0.0.1", "[::1]"].includes(url.hostname)) throw Error("transport");
        if (row.provider === "anthropic" && !row.useKey) throw Error("key");
        const pair = JSON.stringify([row.provider, row.model]);
        if (pairs.has(pair)) throw Error("duplicate");
        pairs.add(pair);
        const original = registry.profiles[row.rowId];
        // A changed destination must never inherit the original credential.
        const id = row.useKey ? original?.api_key_vault_id && sameBinding(row, original)
          ? original.api_key_vault_id : crypto.randomUUID() : null;
        return { provider: row.provider, model: row.model, base_url: row.base_url,
          default: row.default, api_key_vault_id: id };
      });
      onSave(profiles);
    } catch {
      setError(tr("Check model names, unique provider/model pairs, HTTP(S) endpoints and key requirements. Keys require HTTPS or numeric loopback.", "請檢查模型名稱、Provider／Model 是否重複、HTTP(S) 端點及金鑰需求。使用金鑰必須為 HTTPS 或數字形式的本機位址。"));
    }
  }

  return <section className="rust-managed-editor">
    <h3>{tr("Manage model profiles", "管理模型設定")}</h3>
    <p>{tr("Save changes to apply them to new requests. Enter API keys separately in the encrypted key section after saving. Do not embed secrets in URLs.", "儲存後套用至新請求。請在儲存後至加密金鑰區設定 API Key，不要將密碼或金鑰放在網址中。")}</p>
    {draft.length === 0 && <p>{tr("No models. AI inference is disabled.", "沒有模型，AI 推論已停用。")}</p>}
    {draft.map(row => <fieldset key={row.rowId} className="rust-ai-row rust-managed-row" data-profile-row={row.rowId} disabled={busy}>
      <legend>{tr("Model", "模型")} {row.rowId + 1}</legend>
      <label htmlFor={"managed-provider-" + row.rowId}>Provider</label>
      <select id={"managed-provider-" + row.rowId} className="settings-select" value={row.provider}
        onChange={e => update(row.rowId, { provider: e.target.value, ...(e.target.value === "anthropic" ? { useKey: true } : {}) })}>
        <option value="openai">OpenAI-compatible / Custom</option>
        <option value="ollama">Ollama</option>
        <option value="anthropic">Anthropic</option>
      </select>
      <label htmlFor={"managed-model-" + row.rowId}>{tr("Model ID", "模型 ID")}</label>
      <input id={"managed-model-" + row.rowId} className="settings-input" value={row.model} maxLength={160}
        autoComplete="off" onChange={e => update(row.rowId, { model: e.target.value })}/>
      <label htmlFor={"managed-url-" + row.rowId}>API Endpoint (Base URL)</label>
      <input id={"managed-url-" + row.rowId} className="settings-input" value={row.base_url} maxLength={2048}
        autoComplete="off" spellCheck={false} placeholder={row.provider === "ollama" ? "http://127.0.0.1:11434" : "https://api.example.com/v1"}
        onChange={e => update(row.rowId, { base_url: e.target.value })}/>
      <label><input className="rust-managed-key" type="checkbox" checked={row.useKey} disabled={row.provider === "anthropic"}
        onChange={e => update(row.rowId, { useKey: e.target.checked })}/> {tr("Use encrypted API key", "使用加密 API Key")}</label>
      <label><input className="rust-managed-default" type="radio" name="managed-default" checked={row.default}
        onChange={() => { setDirty(true); setError(""); setDraft(rows => rows.map(p => ({ ...p, default: p.rowId === row.rowId }))); }}/> {tr("Default model", "預設模型")}</label>
      <button type="button" className="settings-btn settings-btn-secondary rust-managed-remove" onClick={() => {
        setDraft(rows => rows.filter(p => p.rowId !== row.rowId)); setDirty(true); setError("");
      }}>{tr("Remove model", "移除模型")}</button>
    </fieldset>)}
    {error && <p role="alert">{error}</p>}
    <div className="settings-inline-actions">
      <button type="button" className="settings-btn settings-btn-secondary rust-managed-add" disabled={busy || draft.length >= 16} onClick={add}>{tr("Add model", "新增模型")}</button>
      <button type="button" className="settings-btn settings-btn-primary rust-managed-save" disabled={busy || !dirty} onClick={submit}>{tr("Save profiles", "儲存模型設定")}</button>
      <button type="button" className="settings-btn settings-btn-secondary" disabled={busy || !dirty} onClick={() => {
        setDraft(registry.profiles.map((p, i) => ({ ...p, rowId: i, useKey: !!p.api_key_vault_id })));
        setNextId(registry.profiles.length); setDirty(false); setError("");
      }}>{tr("Discard edits", "取消修改")}</button>
    </div>
  </section>;
}
