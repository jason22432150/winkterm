"use client";

import { useState } from "react";
import axios from "@/lib/axios";
import { getApiBaseUrl } from "@/lib/config";

interface ObservedHost {
  host: string;
  port: number;
  algorithm: string;
  fingerprint_sha256: string;
  trust: "unknown" | "trusted" | "changed";
}
interface SftpListing {
  relative_path: string;
  entries: Array<{ name: string; is_dir: boolean; size?: number | null }>;
  truncated: boolean;
}
interface Props {
  onConnect: (conn: { id: string; sessionId: string; title: string; host: string }) => void;
}

function requireSafeTransport() {
  const url = new URL(getApiBaseUrl() || window.location.origin, window.location.href);
  if (url.protocol !== "https:" &&
      !["localhost", "127.0.0.1", "[::1]"].includes(url.hostname)) {
    throw new Error("遠端服務必須使用 HTTPS，本機 localhost 測試除外。");
  }
}

function newId(prefix: string): string {
  return prefix + "-" + crypto.randomUUID().replace(/-/g, "");
}

export default function RustSSHPanel({ onConnect }: Props) {
  const [host, setHost] = useState("");
  const [port, setPort] = useState(22);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [authType, setAuthType] = useState<"password" | "key">("password");
  const [privateKey, setPrivateKey] = useState("");
  const [keyFileName, setKeyFileName] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [manualFingerprint, setManualFingerprint] = useState("");
  const [observed, setObserved] = useState<ObservedHost | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [remotePath, setRemotePath] = useState(".");
  const [listing, setListing] = useState<SftpListing | null>(null);

  const invalidateKey = () => {
    setObserved(null);
    setManualFingerprint("");
    setListing(null);
    setMessage("");
  };

  const probe = async () => {
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const result = await axios.post<ObservedHost>("/api/ssh/host-key/probe", { host, port });
      setObserved(result.data);
      setManualFingerprint("");
    } catch {
      setObserved(null);
      setMessage("無法取得主機指紋，請檢查 Rust 後端、連線和存取金鑰。");
    } finally {
      setBusy(false);
    }
  };

  const trust = async () => {
    if (!observed || observed.trust !== "unknown") return;
    if (manualFingerprint.trim() !== observed.fingerprint_sha256) {
      setMessage("請先從伺服器主控台或管理員獨立核對完整指紋。");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      await axios.post("/api/ssh/host-key/trust", {
        host: observed.host,
        port: observed.port,
        expected_fingerprint_sha256: manualFingerprint.trim(),
      });
      setObserved({ ...observed, trust: "trusted" });
      setMessage("已儲存經確認的主機金鑰。");
    } catch {
      setMessage("金鑰確認失敗，主機金鑰可能已變更；請停止連線並重新核對。");
    } finally {
      setBusy(false);
    }
  };

  const connect = async () => {
    if (!observed || observed.trust !== "trusted" || !username ||
        (authType === "password" ? !password : !privateKey)) {
      setMessage("請先信任主機金鑰，並提供登入帳號與所選認證方式的憑證。");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const sessionId = newId("ssh");
      const connectionId = newId("conn");
      await axios.post("/api/ssh/sessions", {
        session_id: sessionId,
        connection_id: connectionId,
        host: observed.host,
        port: observed.port,
        username,
        auth_type: authType,
        ...(authType === "password"
          ? { password }
          : { private_key: privateKey, passphrase: passphrase || undefined }),
        cols: 80,
        rows: 24,
      });
      setPassword("");
      setPrivateKey("");
      setPassphrase("");
      setKeyFileName("");
      onConnect({
        id: connectionId,
        sessionId,
        title: username + "@" + observed.host,
        host: observed.host,
      });
    } catch {
      setMessage("無法建立 SSH Shell，請檢查主機信任狀態或登入資訊。");
    } finally {
      // JS heap memory cannot be guaranteed to be zeroized immediately, so
      // never persist credentials and clear the React fields after each try.
      setPassword("");
      setPrivateKey("");
      setPassphrase("");
      setKeyFileName("");
      setBusy(false);
    }
  };

  const listSftp = async () => {
    if (!observed || observed.trust !== "trusted" || !username ||
        (authType === "password" ? !password : !privateKey)) {
      setMessage("請先驗證 SSH 主機並提供登入憑證。");
      return;
    }
    setBusy(true);
    setListing(null);
    setMessage("");
    try {
      requireSafeTransport();
      const response = await axios.post<{ directory: SftpListing }>("/api/ssh/sftp/list", {
        host: observed.host,
        port: observed.port,
        username,
        auth_type: authType,
        ...(authType === "password"
          ? { password }
          : { private_key: privateKey, passphrase: passphrase || undefined }),
        path: remotePath || ".",
      });
      setListing(response.data.directory);
    } catch {
      setMessage("讀取 SFTP 目錄失敗，請確認相對路徑仍位於 SSH 帳號家目錄內。");
    } finally {
      setBusy(false);
    }
  };

  const clearSecrets = () => {
    setPassword("");
    setPrivateKey("");
    setPassphrase("");
    setKeyFileName("");
    setListing(null);
  };

  const loadPrivateKey = async (file: File | undefined) => {
    setPrivateKey("");
    setKeyFileName("");
    if (!file) return;
    if (file.size > 64 * 1024) {
      setMessage("私鑰超過 64 KiB 上限。");
      return;
    }
    try {
      const value = await file.text();
      if (!value.includes("-----BEGIN ") || !value.includes("PRIVATE KEY-----")) {
        setMessage("請選擇 PEM 格式的 SSH 私鑰。");
        return;
      }
      setPrivateKey(value);
      setKeyFileName(file.name);
      setMessage("已在瀏覽器記憶體讀取私鑰，尚未傳送到伺服器。");
    } catch {
      setMessage("無法讀取所選私鑰檔案。");
    }
  };

  return (
    <section aria-label="Rust SSH 測試面板"
      style={{ padding: 16, display: "grid", gap: 12 }}>
      <h3>Rust SSH — Alpha</h3>
      <p>僅供 Alpha 測試。密碼或私鑰僅用於當次認證，不儲存到 Rust 資料庫。遠端 API 需要 HTTPS。</p>
      <label>
        SSH 主機
        <input value={host} disabled={busy}
          onChange={(e) => { setHost(e.target.value); invalidateKey(); }}
          placeholder="server.example" />
      </label>
      <label>
        Port
        <input type="number" min={1} max={65535} value={port} disabled={busy}
          onChange={(e) => { setPort(Number(e.target.value)); invalidateKey(); }} />
      </label>
      <button disabled={busy || !host.trim()} onClick={() => void probe()}>
        檢查 SSH 主機指紋
      </button>
      {observed && (
        <>
          <p>主機金鑰：{observed.algorithm}</p>
          <code style={{ overflowWrap: "anywhere" }}>{observed.fingerprint_sha256}</code>
          {observed.trust === "changed" && (
            <p role="alert">主機金鑰已變更，為安全起見禁止連線。</p>
          )}
          {observed.trust === "unknown" && (
            <>
              <p>請從伺服器管理員或可信任的主控台獨立取得指紋，不要只相信這裡的值。</p>
              <label>
                已核對的完整 SHA-256 指紋
                <input value={manualFingerprint} disabled={busy}
                  onChange={(e) => setManualFingerprint(e.target.value)}
                  placeholder="SHA256:..." />
              </label>
              <button disabled={busy || !manualFingerprint}
                onClick={() => void trust()}>確認並信任主機</button>
            </>
          )}
          {observed.trust === "trusted" && (
            <>
              <p>已信任此 SSH 主機。</p>
              <label>
                使用者名稱
                <input autoComplete="username" value={username} disabled={busy}
                  onChange={(e) => setUsername(e.target.value)} />
              </label>
              <label>
                認證方式
                <select value={authType} disabled={busy}
                  onChange={(e) => {
                    setAuthType(e.target.value as "password" | "key");
                    setPassword("");
                    setPrivateKey("");
                    setPassphrase("");
                    setKeyFileName("");
                  }}>
                  <option value="password">SSH 密碼</option>
                  <option value="key">PEM 私鑰（僅此連線使用）</option>
                </select>
              </label>
              {authType === "password" ? (
                <label>
                  SSH 密碼
                  <input type="password" autoComplete="off" value={password} disabled={busy}
                    onChange={(e) => setPassword(e.target.value)} />
                </label>
              ) : (
                <>
                  <label>
                    選擇 PEM 私鑰檔案（不會保存到 Rust 資料庫）
                    <input type="file" accept=".pem,.key,.rsa,.txt"
                      disabled={busy}
                      onChange={(e) => void loadPrivateKey(e.target.files?.[0])} />
                  </label>
                  {keyFileName && <p>已讀取：{keyFileName}</p>}
                  <label>
                    私鑰密碼（如有）
                    <input type="password" autoComplete="off" value={passphrase} disabled={busy}
                      onChange={(e) => setPassphrase(e.target.value)} />
                  </label>
                </>
              )}
              <button disabled={busy || !username ||
                (authType === "password" ? !password : !privateKey)}
                onClick={() => void connect()}>建立 Rust SSH 終端機</button>
              <div style={{ display: "grid", gap: 8 }}>
                <h4>SFTP 目錄瀏覽（唯讀）</h4>
                <p>僅允許家目錄內的相對路徑；不支援下載、刪除或上傳。</p>
                <label>
                  相對路徑（. 表示家目錄）
                  <input value={remotePath} disabled={busy}
                    onChange={(e) => { setRemotePath(e.target.value); setListing(null); }} />
                </label>
                <button disabled={busy || !username ||
                  (authType === "password" ? !password : !privateKey)}
                  onClick={() => void listSftp()}>讀取 SFTP 目錄</button>
                <button disabled={busy} onClick={clearSecrets}>清除登入憑證</button>
                {listing && (
                  <div>
                    <p>目錄：{listing.relative_path}（{listing.entries.length} 項）</p>
                    {listing.truncated && <p>資料超過 200 項，只顯示部分結果。</p>}
                    <ul>
                      {listing.entries.map((entry) => (
                        <li key={entry.name}>
                          {entry.is_dir ? "📁" : "📄"} {entry.name}
                          {typeof entry.size === "number" ? " (" + entry.size + " bytes)" : ""}
                        </li>
                      ))}
                    </ul>
                  </div>
                )}
              </div>
            </>
          )}
        </>
      )}
      {message && <p role="status">{message}</p>}
    </section>
  );
}
