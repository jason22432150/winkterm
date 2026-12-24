"use client";

import {useAppDialog} from "@/lib/appConfirmation";
import { useState } from "react";
import { parseVncPort } from "@/components/VNCViewer/rustTransport";
import { isAxiosError } from "axios";
import axios from "@/lib/axios";
import { getApiBaseUrl } from "@/lib/config";
import { buildSshAuth, inlineSshAuth, assertSafeTransport, parseSshPort } from "./credentialAuth";
import { validDirectoryPath, sftpChild, breadcrumbs, parentPath, visibleEntries, formatSftpSize,
  formatSftpModified, uploadMode, downloadMode, MAX_TRANSFER_BYTES, type SftpEntry, type SftpSort } from "./sftpNavigation";

interface SavedCredential {
  id: string;
  label: string;
  host: string;
  port: number;
  username: string;
  auth_type: "password" | "key";
}

function vaultError(error: unknown): string {
  const status = isAxiosError(error) ? error.response?.status : undefined;
  if (status === 401) return "存取金鑰無效或已撤銷，請重新登入。";
  if (status === 403) return "憑證庫未啟用，或目前帳號沒有使用權限。仍可使用原有的臨時認證方式（依帳號權限）。";
  if (status === 404) return "憑證不存在或已刪除，請重新整理清單。";
  if (status === 409) return "無法儲存憑證，請確認憑證庫設定及每人 12 筆上限。";
  if (status === 400) return "憑證資料格式不正確，請確認名稱、帳號與認證資料。";
  return "憑證庫操作失敗，請確認 HTTPS、後端連線與帳號權限。";
}

interface ObservedHost {
  host: string;
  port: number;
  algorithm: string;
  fingerprint_sha256: string;
  trust: "unknown" | "trusted" | "changed";
}
interface SftpListing {
  relative_path: string;
  entries: SftpEntry[];
  truncated: boolean;
}
interface TransferResult {
  relative_path: string;
  size: number;
  sha256: string;
  created?: boolean;
  data_base64?: string;
}
interface DownloadRange {
  relative_path: string;
  offset: number;
  total_bytes: number;
  modified: number | null;
  length: number;
  sha256: string;
  data_base64: string;
}
interface ChunkUploadStatus {
  upload_id: string;
  relative_path: string;
  expected_sha256: string;
  offset: number;
  total_bytes: number;
  chunk_bytes: number;
  expires_in_seconds: number;
}
interface ChunkUploadResponse {
  upload: ChunkUploadStatus;
}
interface Props {
  onConnect: (conn: { id: string; sessionId: string; title: string; host: string }) => void;
  onVncConnect?: (credentialId: string, title: string, port: number) => void;
}

function requireSafeTransport() {
  assertSafeTransport(window.location.href, getApiBaseUrl(), axios.defaults.baseURL);
}

function newId(prefix: string): string {
  return prefix + "-" + crypto.randomUUID().replace(/-/g, "");
}

export default function RustSSHPanel({ onConnect, onVncConnect }: Props) {
  const {confirm}=useAppDialog("zh");
  const [vncPortInput, setVncPortInput] = useState("5900");
  const vncPort = parseVncPort(vncPortInput);
  const [host, setHost] = useState("");
  const [portInput, setPortInput] = useState("22");
  const port = parseSshPort(portInput);
  const [username, setUsername] = useState("");
  const [credentials, setCredentials] = useState<SavedCredential[]>([]);
  const [vaultAvailable, setVaultAvailable] = useState(false);
  const [credentialId, setCredentialId] = useState("");
  const [credentialLabel, setCredentialLabel] = useState("");
  const [renameTarget, setRenameTarget] = useState<SavedCredential | null>(null);
  const [renameLabel, setRenameLabel] = useState("");
  const [replaceTarget, setReplaceTarget] = useState<SavedCredential | null>(null);
  const [keyPickerVersion, setKeyPickerVersion] = useState(0);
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
  const [fileSearch, setFileSearch] = useState("");
  const [fileSort, setFileSort] = useState<SftpSort>("name");
  const [sortDescending, setSortDescending] = useState(false);
  const [newDirectoryName, setNewDirectoryName] = useState("");
  const [entryRename, setEntryRename] = useState<{parent:string;name:string;is_dir:boolean}|null>(null);
  const [entryRenameName, setEntryRenameName] = useState("");
  const [entryDelete, setEntryDelete] = useState<{parent:string;name:string;is_dir:boolean}|null>(null);
  const [deleteConfirmation, setDeleteConfirmation] = useState("");
  const [uploadFile, setUploadFile] = useState<File | null>(null);
  const [uploadPath, setUploadPath] = useState("");
  const [preferResumable, setPreferResumable] = useState(false);
  const [filePickerKey, setFilePickerKey] = useState(0);
  const [chunkUpload, setChunkUpload] = useState<{
    uploadId: string; size: number; fullSha256: string; path: string; fileName: string;
  } | null>(null);
  const [chunkProgress, setChunkProgress] = useState(0);
  const [pendingUploads, setPendingUploads] = useState<ChunkUploadStatus[]>([]);
  const [downloadProgress, setDownloadProgress] = useState<number | null>(null);

  const selectedUploadMode = uploadFile ? uploadMode(uploadFile.size, uploadPath, preferResumable || chunkUpload !== null) : null;
  const selectedCredential = credentials.find(item => item.id === credentialId);
  const inlineAuth = () => inlineSshAuth({ authType, password, privateKey, passphrase });
  const hasInlineAuth = () => inlineAuth() !== null;
  const authPayload = () => buildSshAuth(observed, username, credentialId,
    selectedCredential, { authType, password, privateKey, passphrase });
  const hasAuth = () => authPayload() !== null;
  const sshAuth = () => {
    const payload = authPayload();
    if (!payload) throw new Error("SSH authentication is not ready");
    return payload;
  };

  const clearInlineSecrets = () => {
    setPassword("");
    setPrivateKey("");
    setPassphrase("");
    setKeyFileName("");
    setKeyPickerVersion(value => value + 1);
  };

  const resetTransferView = () => {
    setListing(null);
    setRemotePath(".");
    setFileSearch("");
    setUploadFile(null);
    setUploadPath("");
    setPreferResumable(false);
    setFilePickerKey(value=>value+1);
    setNewDirectoryName("");
    setEntryRename(null);
    setEntryRenameName("");
    setEntryDelete(null);
    setDeleteConfirmation("");
    setPendingUploads([]);
    setChunkUpload(null);
    setChunkProgress(0);
  };

  const invalidateKey = () => {
    setObserved(null);
    setManualFingerprint("");
    resetTransferView();
    setMessage("");
  };

  const refreshCredentials = async () => {
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const response = await axios.get<{ credentials: SavedCredential[] }>("/api/ssh/credentials");
      setCredentials(response.data.credentials);
      setVaultAvailable(true);
      if (credentialId && !response.data.credentials.some(item => item.id === credentialId)) {
        setCredentialId("");
        resetTransferView();
      }
      setMessage("已更新目前帳號的憑證清單。");
    } catch (error) {
      setCredentials([]);
      setVaultAvailable(false);
      setCredentialId("");
      resetTransferView();
      setMessage(vaultError(error));
    } finally {
      setBusy(false);
    }
  };

  const selectCredential = (item: SavedCredential) => {
    setReplaceTarget(null);
    clearInlineSecrets();
    setHost(item.host);
    setPortInput(String(item.port));
    setUsername(item.username);
    setCredentialId(item.id);
    invalidateKey();
    setMessage("已選取憑證，請重新檢查並確認 SSH 主機指紋。");
  };

  const beginReplacement = (item: SavedCredential) => {
    setRenameTarget(null);
    setRenameLabel("");
    setReplaceTarget(item);
    setCredentialId("");
    clearInlineSecrets();
    setHost(item.host);
    setPortInput(String(item.port));
    setUsername(item.username);
    setAuthType(item.auth_type);
    setCredentialLabel(item.label);
    invalidateKey();
    setMessage("請重新檢查主機指紋並輸入新的登入資料；原憑證仍保留至替換成功。");
  };

  const saveCredential = async () => {
    if (!vaultAvailable || credentialId || !observed || observed.trust !== "trusted"
      || !username.trim() || !credentialLabel.trim() || !hasInlineAuth()) return;
    const auth = inlineAuth();
    if (!auth) return;
    const old = replaceTarget;
    if (old && !await confirm("確定以新登入資料替換「" + old.label + "」？舊憑證 ID 將失效，已建立的 SSH 連線可能仍存在，VNC 需重新連線。",{title:"替換 SSH 憑證",confirmLabel:"確認替換",danger:true})) return;
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const response = await axios.post<{ credential: SavedCredential }>(
        old ? "/api/ssh/credentials/" + encodeURIComponent(old.id) + "/replace" : "/api/ssh/credentials", {
        label: credentialLabel.trim(),
        host: observed.host,
        port: observed.port,
        username,
        ...auth,
        ...(old ? {expected_label:old.label,fingerprint_sha256:observed.fingerprint_sha256} : {}),
      });
      const item = response.data.credential;
      if (old && (item.id === old.id || item.label !== credentialLabel.trim() ||
          item.host !== observed.host.toLowerCase() || item.port !== observed.port ||
          item.username !== username || item.auth_type !== auth.auth_type))
        throw new Error("Unexpected replacement response");
      setCredentials(items => [...items.filter(existing => existing.id !== item.id && existing.id !== old?.id), item]);
      setCredentialId(item.id);
      setReplaceTarget(null);
      setCredentialLabel("");
      resetTransferView();
      setMessage(old ? "已替換並選取新憑證，請驗證遠端登入。"
        : "已加密儲存並選取憑證。儲存不代表遠端登入已驗證；可讀取 SFTP 目錄或建立 SSH 終端機確認。");
    } catch (error) {
      setMessage(old && isAxiosError(error) && error.response?.status === 409
        ? "替換未完成，請重新整理憑證並確認主機指紋及登入資料。" : vaultError(error));
    } finally {
      clearInlineSecrets();
      setBusy(false);
    }
  };

  const renameCredential = async () => {
    const item = renameTarget;
    const label = renameLabel.trim();
    if (!item || busy || !label || label === item.label ||
        new TextEncoder().encode(label).length > 80 || /[\x00-\x1f\x7f-\x9f]/.test(label)) return;
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const response = await axios.put<{ credential: SavedCredential }>(
        "/api/ssh/credentials/" + encodeURIComponent(item.id) + "/label",
        { expected_label: item.label, label });
      const updated = response.data.credential;
      if (updated.id !== item.id || updated.label !== label || updated.host !== item.host ||
          updated.port !== item.port || updated.username !== item.username || updated.auth_type !== item.auth_type)
        throw new Error("Unexpected saved credential response");
      setCredentials(items => items.map(existing => existing.id === item.id ? updated : existing));
      setRenameTarget(null);
      setRenameLabel("");
      setMessage("已更新憑證名稱，登入資料及主機設定未變更。");
    } catch (error) {
      const status = isAxiosError(error) ? error.response?.status : undefined;
      setMessage(status === 409 ? "名稱已變更或憑證庫無法驗證，請取消編輯並重新整理清單。" : vaultError(error));
    } finally { setBusy(false); }
  };

  const deleteCredential = async (item: SavedCredential) => {
    if (!await confirm("確定刪除此加密憑證「" + item.label + "」？已建立的 SSH 連線不會因此中斷。",{title:"刪除 SSH 憑證",confirmLabel:"確認刪除",danger:true})) return;
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const response = await axios.delete<{ deleted: boolean }>("/api/ssh/credentials/" + encodeURIComponent(item.id));
      if (!response.data.deleted) throw new Error("Credential deletion not confirmed");
      setCredentials(items => items.filter(existing => existing.id !== item.id));
      if (credentialId === item.id) {
        setCredentialId("");
        resetTransferView();
      }
      setMessage("已刪除加密憑證，後續請重新選取或輸入登入資料。");
    } catch (error) {
      setMessage(vaultError(error));
    } finally {
      setBusy(false);
    }
  };

  const probe = async () => {
    if (!host.trim() || port === null) {
      setMessage("請輸入有效的 SSH 主機與 1–65535 的連接埠。");
      return;
    }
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
        !hasAuth()) {
      setMessage("請先信任主機金鑰，並提供登入帳號與所選認證方式的憑證。");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const sessionId = newId("ssh");
      const response = await axios.post<{ connection_id: string; session_id: string }>("/api/ssh/sessions", {
        session_id: sessionId,
        host: observed.host,
        port: observed.port,
        username,
        ...sshAuth(),
        cols: 80,
        rows: 24,
      });
      const connectionId = response.data.connection_id;
      if (response.data.session_id !== sessionId || !/^conn-[0-9a-f]{32}$/.test(connectionId)) {
        throw new Error("Invalid SSH session capability returned by backend");
      }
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
      clearInlineSecrets();
      setBusy(false);
    }
  };

  const listSftp = async (path = remotePath || ".") => {
    if (busy || !validDirectoryPath(path)) return;
    setRemotePath(path);
    setFileSearch("");
    setNewDirectoryName("");
    setEntryRename(null);
    setEntryRenameName("");
    setEntryDelete(null);
    setDeleteConfirmation("");
    if (!observed || observed.trust !== "trusted" || !username ||
        !hasAuth()) {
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
        ...sshAuth(),
        path,
      });
      if (response.data.directory.relative_path !== path) throw new Error("Unexpected directory listing");
      setListing(response.data.directory);
      if (credentialId) setMessage("已使用儲存的憑證完成 SSH 認證並讀取 SFTP 目錄。");
    } catch (error) {
      const status = isAxiosError(error) ? error.response?.status : undefined;
      setMessage(credentialId && [401, 403, 404].includes(status ?? 0)
        ? vaultError(error)
        : "讀取 SFTP 目錄失敗，請確認 SSH 登入資料及相對路徑。");
    } finally {
      setBusy(false);
    }
  };

  const readyForTransfer = () =>
    observed?.trust === "trusted" && username.trim().length > 0 &&
    hasAuth();

  const transferAuth = () => {
    if (!observed || !hasAuth()) throw new Error("SSH host or credential has not been verified");
    return {
      host: observed.host,
      port: observed.port,
      username,
      ...sshAuth(),
    };
  };

  const childPath = (name: string) => {
    if (!listing || listing.relative_path !== (remotePath || ".")) return null;
    if (!name || name !== name.trim() || name === "." || name === ".." ||
        /[/:\\\x00-\x1f\x7f]/.test(name) || name.toLowerCase().startsWith(".winkterm-upload-")) return null;
    return sftpChild(listing.relative_path,name);
  };

  const newDirectoryPath = () => childPath(newDirectoryName);
  const renameDestination = () => {
    if (!entryRename || entryRename.parent !== listing?.relative_path ||
        entryRename.name === entryRenameName ||
        !listing.entries.some(item=>item.name===entryRename.name && item.is_dir===entryRename.is_dir)) return null;
    return childPath(entryRenameName);
  };

  const deletePath = () => {
    if (!entryDelete || entryDelete.parent !== listing?.relative_path ||
        !listing.entries.some(item=>item.name===entryDelete.name && item.is_dir===entryDelete.is_dir)) return null;
    // Existing names may have leading/trailing spaces; never trim the
    // displayed name or exact confirmation into another remote path.
    return sftpChild(entryDelete.parent,entryDelete.name);
  };

  const deleteEntry = async () => {
    const path = deletePath();
    const item = entryDelete;
    if (busy || chunkUpload || !path || !item || deleteConfirmation !== path || !readyForTransfer()) return;
    setBusy(true);
    setMessage("");
    let confirmed = false;
    try {
      requireSafeTransport();
      const auth = transferAuth();
      const response = await axios.post<{entry:{relative_path:string;is_dir:boolean;deleted:boolean}}>("/api/ssh/sftp/delete",{
        ...auth,path,confirmation:deleteConfirmation,is_dir:item.is_dir,
      });
      const result = response.data.entry;
      if (result.relative_path !== path || result.is_dir !== item.is_dir || result.deleted !== true)
        throw new Error("Unexpected deletion acknowledgement");
      confirmed = true;
      requireSafeTransport();
      const refreshed = await axios.post<{directory:SftpListing}>("/api/ssh/sftp/list",{...auth,path:item.parent});
      if (refreshed.data.directory.relative_path !== item.parent) throw new Error("Unexpected directory listing");
      setListing(refreshed.data.directory);
      setMessage("已刪除遠端項目。");
    } catch {
      setListing(null);
      setMessage(confirmed ? "刪除已完成，但清單更新失敗，請重新讀取目錄。"
        : "無法確認刪除結果，請重新讀取目錄確認後再試。只能刪除空資料夾。");
    } finally {
      setEntryDelete(null);
      setDeleteConfirmation("");
      setBusy(false);
    }
  };

  const renameEntry = async () => {
    const destination = renameDestination();
    const item = entryRename;
    if (busy || !destination || !item || !readyForTransfer()) return;
    const path = sftpChild(item.parent,item.name);
    if (!path) return;
    if (!await confirm("確定重新命名「" + path + "」為「" + destination + "」？不覆蓋同名項目。",{title:"重新命名遠端項目",confirmLabel:"確認重新命名"})) return;
    setBusy(true);
    setMessage("");
    let confirmed = false;
    try {
      requireSafeTransport();
      const auth = transferAuth();
      const response = await axios.post<{entry:{old_path:string;relative_path:string;is_dir:boolean}}>("/api/ssh/sftp/rename",{
        ...auth,path,new_name:entryRenameName,is_dir:item.is_dir,
      });
      const result = response.data.entry;
      if (result.old_path !== path || result.relative_path !== destination || result.is_dir !== item.is_dir)
        throw new Error("Unexpected rename acknowledgement");
      confirmed = true;
      requireSafeTransport();
      const refreshed = await axios.post<{directory:SftpListing}>("/api/ssh/sftp/list",{...auth,path:item.parent});
      if (refreshed.data.directory.relative_path !== item.parent) throw new Error("Unexpected directory listing");
      setListing(refreshed.data.directory);
      setMessage("已重新命名遠端項目。");
    } catch {
      setListing(null);
      setMessage(confirmed ? "重新命名已完成，但清單更新失敗，請重新讀取目錄。"
        : "無法確認重新命名結果，請重新讀取目錄確認後再試。");
    } finally {
      setEntryRename(null);
      setEntryRenameName("");
      setBusy(false);
    }
  };

  const createDirectory = async () => {
    const path = newDirectoryPath();
    const parent = listing?.relative_path;
    if (busy || !path || !parent || !readyForTransfer()) return;
    setBusy(true);
    setMessage("");
    let confirmed = false;
    try {
      requireSafeTransport();
      const auth = transferAuth();
      const response = await axios.post<{directory:{relative_path:string;created:boolean}}>("/api/ssh/sftp/mkdir", {
        ...auth, path,
      });
      if (response.status !== 201 || response.data.directory.relative_path !== path ||
          response.data.directory.created !== true) throw new Error("Directory creation not confirmed");
      confirmed = true;
      setNewDirectoryName("");
      // Refresh the same parent with the same selected authentication.
      requireSafeTransport();
      const refreshed = await axios.post<{directory:SftpListing}>("/api/ssh/sftp/list",{...auth,path:parent});
      if (refreshed.data.directory.relative_path !== parent) throw new Error("Unexpected directory listing");
      setListing(refreshed.data.directory);
      setMessage("已建立遠端資料夾。");
    } catch {
      setListing(null);
      setMessage(confirmed ? "資料夾已建立，但清單更新失敗，請重新讀取目錄。"
        : "無法確認資料夾是否建立，請重新讀取目錄確認後再試；同名項目不會覆蓋。");
    } finally { setBusy(false); }
  };

  const digestHex = async (value: ArrayBuffer) => {
    const hash = await crypto.subtle.digest("SHA-256", value);
    return Array.from(new Uint8Array(hash), b => b.toString(16).padStart(2, "0")).join("");
  };

  const encodeBase64 = (bytes: Uint8Array): string => {
    let content = "";
    for (let offset = 0; offset < bytes.length; offset += 8192) {
      content += String.fromCharCode(...bytes.subarray(offset, offset + 8192));
    }
    return btoa(content);
  };

  const downloadFile = async (path: string) => {
    if (!readyForTransfer()) {
      setMessage("下載前請先提供有效的 SSH 認證憑證。");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const response = await axios.post<{ file: TransferResult }>("/api/ssh/sftp/download", {
        ...transferAuth(), path,
      });
      const file = response.data.file;
      if (file.relative_path !== path || typeof file.data_base64 !== "string" ||
          !Number.isSafeInteger(file.size) || file.size < 0 || file.size > 1024 * 1024 ||
          file.data_base64.length > Math.ceil(file.size / 3) * 4) {
        throw new Error("Invalid download metadata");
      }
      const binary = atob(file.data_base64);
      const bytes = new Uint8Array(binary.length);
      for (let index = 0; index < binary.length; index += 1) {
        bytes[index] = binary.charCodeAt(index);
      }
      if (bytes.length !== file.size || await digestHex(bytes.buffer) !== file.sha256) {
        throw new Error("SFTP download SHA256 verification failed");
      }
      const blob = new Blob([bytes.buffer], { type: "application/octet-stream" });
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = path.split("/").pop() || "download.bin";
      document.body.appendChild(link);
      link.click();
      link.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 15000);
      setMessage("下載完成，SHA-256 校驗通過。");
    } catch {
      setMessage("檔案下載失敗或 SHA-256 校驗不一致。");
    } finally {
      setBusy(false);
    }
  };

  const uploadSelected = async () => {
    if (busy || chunkUpload || !readyForTransfer() || !uploadFile || uploadMode(uploadFile.size, uploadPath) !== "single") {
      setMessage("請先選擇 1 MiB 內的檔案、上傳位置及有效的 SSH 憑證。");
      return;
    }
    if (uploadFile.size === 0 || uploadFile.size > 1024 * 1024) {
      setMessage("Alpha 僅允許大於 0 且不超過 1 MiB 的檔案。");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const data = await uploadFile.arrayBuffer();
      const sha256 = await digestHex(data);
      const response = await axios.post<{ file: TransferResult }>("/api/ssh/sftp/upload", {
        ...transferAuth(),
        path: uploadPath,
        data_base64: encodeBase64(new Uint8Array(data)),
        sha256,
      });
      if (response.data.file.relative_path !== uploadPath || response.data.file.sha256 !== sha256 ||
          response.data.file.size !== uploadFile.size ||
          !response.data.file.created) {
        throw new Error("Upload acknowledgement failed integrity checks");
      }
      setUploadFile(null);
      setUploadPath("");
      setPreferResumable(false);
      setFilePickerKey(value => value + 1);
      setMessage("上傳完成。伺服器不會覆蓋同名檔案，請重新讀取目錄確認。");
    } catch {
      setMessage("上傳失敗。同名檔案、錯誤路徑或大小超過限制都會被拒絕。");
    } finally {
      setBusy(false);
    }
  };

  const downloadByRanges = async (path: string) => {
    if (!readyForTransfer()) {
      setMessage("分段下載前請先提供有效的 SSH 認證憑證。");
      return;
    }
    setBusy(true);
    setMessage("");
    setDownloadProgress(0);
    try {
      requireSafeTransport();
      let offset = 0;
      let total: number | null = null;
      let modified: number | null = null;
      let content: Uint8Array<ArrayBuffer> | null = null;
      while (total === null || offset < total) {
        const result: { data: { range: DownloadRange } } = await axios.post<{ range: DownloadRange }>("/api/ssh/sftp/download/range", {
          ...transferAuth(),
          path, offset,
          ...(total === null ? {} : { expected_total: total }),
          ...(modified === null ? {} : { expected_modified: modified }),
        });
        const range: DownloadRange = result.data.range;
        if (range.relative_path !== path || !Number.isSafeInteger(range.total_bytes) || range.total_bytes <= 0 ||
            range.total_bytes > 32 * 1024 * 1024 || range.offset !== offset ||
            range.length <= 0 || range.length > 256 * 1024 ||
            offset + range.length > range.total_bytes ||
            (total !== null && total !== range.total_bytes) ||
            (total !== null && modified !== range.modified)) {
          throw new Error("Remote SFTP metadata changed or violated limits");
        }
        if (total === null) {
          total = range.total_bytes;
          modified = range.modified;
          content = new Uint8Array(new ArrayBuffer(range.total_bytes));
        }
        const binary = atob(range.data_base64);
        const part = new Uint8Array(new ArrayBuffer(binary.length));
        for (let i = 0; i < binary.length; i += 1) {
          part[i] = binary.charCodeAt(i);
        }
        if (part.length !== range.length || await digestHex(part.buffer) !== range.sha256) {
          throw new Error("SFTP chunk integrity validation failed");
        }
        content?.set(part, offset);
        offset += part.length;
        setDownloadProgress(Math.floor(offset * 100 / range.total_bytes));
      }
      if (!content || !total || offset !== total) throw new Error("Incomplete SFTP download");
      const blob = new Blob([content.buffer], { type: "application/octet-stream" });
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = path.split("/").pop() || "download.bin";
      document.body.appendChild(link);
      link.click();
      link.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 15000);
      setMessage("分段下載完成：全部區塊 SHA-256 校驗通過。");
    } catch {
      setMessage("分段下載失敗。可能是連線中斷、權限不足或遠端檔案已變動。");
    } finally {
      setBusy(false);
      setDownloadProgress(null);
    }
  };

  const uploadByChunks = async () => {
    if (busy || !readyForTransfer() || !uploadFile || !uploadMode(uploadFile.size, uploadPath, true)) {
      setMessage("請選擇不超過 32 MiB 的檔案並提供有效的 SSH 憑證。");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const fileSha256 = await digestHex(await uploadFile.arrayBuffer());
      const auth = transferAuth();
      let session = chunkUpload;
      let status: ChunkUploadStatus;

      if (session) {
        if (session.fullSha256 !== fileSha256 || session.size !== uploadFile.size ||
            session.path !== uploadPath || session.fileName !== uploadFile.name) {
          throw new Error("請先取消目前的分段上傳才能變更檔案");
        }
        const response = await axios.post<ChunkUploadResponse>("/api/ssh/sftp/chunk/status", {
          ...auth, upload_id: session.uploadId,
        });
        status = response.data.upload;
      } else {
        const response = await axios.post<ChunkUploadResponse>("/api/ssh/sftp/chunk/start", {
          ...auth,
          path: uploadPath,
          total_bytes: uploadFile.size,
          sha256: fileSha256,
        });
        status = response.data.upload;
        session = {
          uploadId: status.upload_id,
          size: uploadFile.size,
          fullSha256: fileSha256,
          path: uploadPath,
          fileName: uploadFile.name,
        };
        setChunkUpload(session);
      }
      const matchesStatus = (value: ChunkUploadStatus) => value.upload_id === session?.uploadId &&
        value.relative_path === uploadPath && value.expected_sha256 === fileSha256 &&
        value.total_bytes === uploadFile.size && value.chunk_bytes === 256 * 1024;
      let offset = status.offset;
      if (!matchesStatus(status) || !Number.isSafeInteger(offset) || offset < 0 || offset > uploadFile.size) {
        throw new Error("Invalid upload resume offset");
      }
      setChunkProgress(Math.floor(offset * 100 / uploadFile.size));
      while (offset < uploadFile.size) {
        const end = Math.min(offset + 256 * 1024, uploadFile.size);
        const chunk = await uploadFile.slice(offset, end).arrayBuffer();
        const sha256 = await digestHex(chunk);
        const response = await axios.post<ChunkUploadResponse>("/api/ssh/sftp/chunk/write", {
          ...auth, upload_id: session.uploadId,
          offset, data_base64: encodeBase64(new Uint8Array(chunk)), sha256,
        });
        if (!matchesStatus(response.data.upload) || response.data.upload.offset !== end) {
          throw new Error("Remote SFTP offset mismatch");
        }
        offset = end;
        setChunkProgress(Math.floor(offset * 100 / uploadFile.size));
      }
      const complete = await axios.post<{ completed: boolean }>("/api/ssh/sftp/chunk/finish", {
        ...auth, upload_id: session.uploadId,
      });
      if (!complete.data.completed) throw new Error("SFTP upload not completed");
      setPendingUploads(items => items.filter(item => item.upload_id !== session.uploadId));
      setChunkUpload(null);
      setUploadFile(null);
      setUploadPath("");
      setPreferResumable(false);
      setFilePickerKey(value => value + 1);
      setChunkProgress(100);
      setMessage("分段上傳與 SHA-256 完整性驗證完成，未覆蓋任何既有目的檔名。");
    } catch {
      // Never discard the upload ID on errors; a later click first asks the
      // server for the last confirmed offset and resumes without duplication.
      setMessage("分段上傳中斷。請保留同一個檔案與登入資訊後按「查詢進度並續傳」，或取消暫存。");
    } finally {
      setBusy(false);
    }
  };

  const listPendingUploads = async () => {
    if (!readyForTransfer()) {
      setMessage("請先提供並驗證同一個 SSH 帳號的登入資訊。");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const response = await axios.post<{ uploads: ChunkUploadStatus[] }>(
        "/api/ssh/sftp/chunk/list", transferAuth()
      );
      setPendingUploads(response.data.uploads);
      setMessage(response.data.uploads.length === 0
        ? "這個 SSH 帳號目前沒有已登記的暫存上傳。"
        : "已取得目前帳號的暫存上傳；逾期或不再需要的項目可以明確取消。");
    } catch {
      setPendingUploads([]);
      setMessage("查詢暫存上傳失敗，請確認 SSH 登入憑證與伺服器狀態。");
    } finally {
      setBusy(false);
    }
  };

  const removePendingUpload = async (upload: ChunkUploadStatus) => {
    if (!readyForTransfer()) return;
    if (!await confirm(
      "確定清除遠端暫存上傳「" + upload.relative_path +
      "」？只刪除對應的 WinkTerm 暫存檔，不會刪除正式檔案。",{title:"清除遠端暫存上傳",confirmLabel:"確認清理",danger:true}
    )) return;
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const result = await axios.post<{ aborted: boolean }>(
        "/api/ssh/sftp/chunk/abort", {
          ...transferAuth(), upload_id: upload.upload_id,
        }
      );
      if (!result.data.aborted) throw new Error("SFTP cleanup refused");
      setPendingUploads(items => items.filter(item => item.upload_id !== upload.upload_id));
      if (chunkUpload?.uploadId === upload.upload_id) {
        setChunkUpload(null);
        setChunkProgress(0);
      }
      setMessage("已清除指定的遠端暫存上傳及 SQLite 紀錄。");
    } catch {
      setMessage("清理失敗，暫存紀錄仍保留，請確認 SSH 權限後再試。");
    } finally {
      setBusy(false);
    }
  };

  const recoverChunkUpload = async () => {
    if (busy || chunkUpload || !readyForTransfer() || !uploadFile || !uploadMode(uploadFile.size, uploadPath, true)) {
      setMessage("請先重新選擇原始檔案、輸入 SSH 登入資訊與目的檔名。");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const fileSha256 = await digestHex(await uploadFile.arrayBuffer());
      const response = await axios.post<{ uploads: ChunkUploadStatus[] }>(
        "/api/ssh/sftp/chunk/list", transferAuth()
      );
      const candidates = response.data.uploads.filter(candidate =>
        candidate.relative_path === uploadPath &&
        candidate.expected_sha256 === fileSha256 &&
        candidate.total_bytes === uploadFile.size
      );
      if (candidates.length !== 1) {
        setMessage(candidates.length === 0
          ? "找不到與目前檔案內容、大小及目的檔名都相符的暫存上傳。"
          : "找到多筆相同的暫存上傳，為避免接錯檔案，不會自動選擇。");
        return;
      }
      const upload = candidates[0];
      setChunkUpload({
        uploadId: upload.upload_id,
        size: uploadFile.size,
        fullSha256: fileSha256,
        path: uploadPath,
        fileName: uploadFile.name,
      });
      setChunkProgress(Math.floor(upload.offset * 100 / uploadFile.size));
      setMessage(upload.expires_in_seconds === 0
        ? "已找回逾期的暫存檔；請按「放棄上傳」進行清理。"
        : "已找回 SQLite 上傳進度，可按「查詢進度並續傳」。");
    } catch {
      setMessage("無法找回暫存上傳：請確認 Rust 後端、SSH 主機信任與登入憑證。");
    } finally {
      setBusy(false);
    }
  };

  const abortChunkUpload = async () => {
    if (!chunkUpload || !readyForTransfer()) return;
    setBusy(true);
    setMessage("");
    try {
      requireSafeTransport();
      const response = await axios.post<{ aborted: boolean }>("/api/ssh/sftp/chunk/abort", {
        ...transferAuth(), upload_id: chunkUpload.uploadId,
      });
      if (!response.data.aborted) throw new Error("Unable to abort remote upload");
      setPendingUploads(items => items.filter(item => item.upload_id !== chunkUpload.uploadId));
      setChunkUpload(null);
      setChunkProgress(0);
      setMessage("已取消分段上傳並移除已建立的遠端暫存檔。");
    } catch {
      setMessage("取消失敗，遠端暫存檔可能仍存在，請檢查 SSH 連線後再重試。");
    } finally {
      setBusy(false);
    }
  };

  const clearSecrets = () => {
    clearInlineSecrets();
    setCredentialId("");
    setReplaceTarget(null);
    resetTransferView();
  };

  const loadPrivateKey = async (file: File | undefined) => {
    setPrivateKey("");
    setKeyFileName("");
    if (!file) return;
    if (file.size > 64 * 1024) {
      setMessage("私鑰超過 64 KiB 上限。");
      return;
    }
    setBusy(true);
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
    } finally {
      setBusy(false);
    }
  };

  return (
    <section aria-label="Rust SSH 測試面板"
      style={{ padding: 16, display: "grid", gap: 12 }}>
      <h3>Rust SSH — Alpha</h3>
      <p>僅供 Alpha 測試。臨時登入資料不會儲存；只有明確儲存到憑證庫時才會由 Rust 後端加密保存。遠端 API 需要 HTTPS。</p>
      <div style={{ display: "grid", gap: 8 }}>
        <h4>加密 SSH 憑證庫</h4>
        <button disabled={busy} onClick={() => {
          setRenameTarget(null); setRenameLabel("");
          if (replaceTarget) { setReplaceTarget(null); clearInlineSecrets(); setCredentialLabel(""); invalidateKey(); }
          void refreshCredentials();
        }}>重新整理我的憑證</button>
        {vaultAvailable && <p>已儲存 {credentials.length} / 12 筆；只顯示目前登入帳號的憑證資料。</p>}
        {credentials.length > 0 && (
          <ul>
            {credentials.map(item => (
              <li key={item.id}>
                <span>{item.label} — {item.username}@{item.host}:{item.port}（{item.auth_type === "key" ? "私鑰" : "密碼"}）</span>
                <button disabled={busy} onClick={() => selectCredential(item)}>選取</button>
                <button disabled={busy || Boolean(replaceTarget)} onClick={() => { setRenameTarget(item); setRenameLabel(item.label); }}>重新命名</button>
                <button disabled={busy || Boolean(renameTarget)} onClick={() => beginReplacement(item)}>更換連線設定</button>
                <button disabled={busy || renameTarget?.id === item.id || replaceTarget?.id === item.id} onClick={() => void deleteCredential(item)}>刪除</button>
              </li>
            ))}
          </ul>
        )}
        {renameTarget && (
          <div style={{display:"grid",gap:6}}>
            <label>新憑證名稱
              <input value={renameLabel} maxLength={80} disabled={busy}
                onChange={e => setRenameLabel(e.target.value)} />
            </label>
            <small>只修改名稱，不變更主機或登入資料。正在使用此憑證的 Rust VNC 可能中斷，需手動重新連線。</small>
            <button disabled={busy || !renameLabel.trim() || renameLabel.trim() === renameTarget.label ||
              new TextEncoder().encode(renameLabel.trim()).length > 80}
              onClick={() => void renameCredential()}>儲存新名稱</button>
            <button disabled={busy} onClick={() => {setRenameTarget(null);setRenameLabel("");}}>取消重新命名</button>
          </div>
        )}
        {replaceTarget && (
          <div role="status">
            正在替換：{replaceTarget.label}。請核對主機並重新輸入密碼或私鑰；成功後舊 ID 失效。
            <button disabled={busy} onClick={() => selectCredential(replaceTarget)}>取消替換</button>
          </div>
        )}
        {selectedCredential && (
          <p>已選取：{selectedCredential.label} <button disabled={busy}
            onClick={clearSecrets}>取消選取</button></p>
        )}
      </div>
      <label>
        SSH 主機
        <input value={host} disabled={busy}
          onChange={(e) => { setCredentialId(""); clearInlineSecrets(); setHost(e.target.value); invalidateKey(); }}
          placeholder="server.example" />
      </label>
      <label>
        Port
        <input type="number" min={1} max={65535} step={1} value={portInput} disabled={busy}
          aria-invalid={port === null}
          onChange={(e) => { setCredentialId(""); clearInlineSecrets(); setPortInput(e.target.value); invalidateKey(); }} />
      </label>
      {port === null && <p role="status">連接埠必須是 1–65535 的整數。</p>}
      <button disabled={busy || !host.trim() || port === null} onClick={() => void probe()}>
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
                  onChange={(e) => { setCredentialId(""); clearInlineSecrets(); resetTransferView(); setUsername(e.target.value); }} />
              </label>
              {credentialId ? (
                <p>使用已選取的加密憑證，不會重新傳送 SSH 密碼或私鑰。</p>
              ) : (
              <>
              <label>
                認證方式
                <select value={authType} disabled={busy}
                  onChange={(e) => {
                    setAuthType(e.target.value as "password" | "key");
                    clearInlineSecrets();
                    resetTransferView();
                  }}>
                  <option value="password">SSH 密碼</option>
                  <option value="key">PEM 私鑰（僅此連線使用）</option>
                </select>
              </label>
              {authType === "password" ? (
                <label>
                  SSH 密碼
                  <input type="password" autoComplete="off" value={password} disabled={busy}
                    onChange={(e) => { resetTransferView(); setPassword(e.target.value); }} />
                </label>
              ) : (
                <>
                  <label>
                    選擇 PEM 私鑰檔案（預設不保存）
                    <input key={keyPickerVersion} type="file" accept=".pem,.key,.rsa,.txt"
                      disabled={busy}
                      onChange={(e) => void loadPrivateKey(e.target.files?.[0])} />
                  </label>
                  {keyFileName && <p>已讀取：{keyFileName}</p>}
                  <label>
                    私鑰密碼（如有）
                    <input type="password" autoComplete="off" value={passphrase} disabled={busy}
                      onChange={(e) => { resetTransferView(); setPassphrase(e.target.value); }} />
                  </label>
                </>
              )}
              {vaultAvailable && (
                <>
                  <label>
                    憑證名稱
                    <input value={credentialLabel} maxLength={80} disabled={busy}
                      onChange={(e) => setCredentialLabel(e.target.value)} />
                  </label>
                  <button disabled={busy || !username.trim() || !credentialLabel.trim()
                    || !hasInlineAuth() || (!replaceTarget && credentials.length >= 12)}
                    onClick={() => void saveCredential()}>{replaceTarget ? "確認替換加密憑證" : "加密儲存並選取登入憑證"}</button>
                </>
              )}
              </>
              )}
              <button disabled={busy || !username ||
                !hasAuth()}
                onClick={() => void connect()}>建立 Rust SSH 終端機</button>
              {onVncConnect && (
                <div style={{ display: "grid", gap: 8 }}>
                  <h4>Rust VNC — Alpha</h4>
                  <p>僅使用目前帳號的已儲存 SSH 憑證；不需要先開啟終端機。VNC 密碼在新分頁輸入，不會儲存。</p>
                  <label>VNC Port（5900–5999）
                    <input value={vncPortInput} inputMode="numeric" disabled={busy}
                      onChange={e => setVncPortInput(e.target.value)} aria-invalid={vncPort === null} />
                  </label>
                  <button disabled={busy || !credentialId || !hasAuth() || vncPort === null}
                    onClick={() => {
                      if (!credentialId || !hasAuth() || vncPort === null) return;
                      try {
                        requireSafeTransport();
                        onVncConnect(credentialId, username + "@" + observed.host, vncPort);
                      } catch { setMessage("VNC 需要安全的後端連線，請確認 HTTPS 或本機測試環境。"); }
                    }}>開啟 Rust VNC 分頁</button>
                </div>
              )}
              <div style={{ display: "grid", gap: 8 }}>
                <h4>SFTP 遠端檔案管理</h4>
                {downloadProgress !== null && <p>下載進度：{downloadProgress}%</p>}
                <p>僅允許家目錄內的相對路徑。上傳／下載支援最多 32 MiB（分段）；只允許刪除單一檔案或空資料夾，不支援遞迴刪除。</p>
                <label>
                  相對路徑（. 表示家目錄）
                  <input value={remotePath} disabled={busy}
                    onChange={(e) => { setRemotePath(e.target.value); setListing(null); setFileSearch(""); setNewDirectoryName(""); setEntryRename(null); setEntryRenameName(""); setEntryDelete(null); setDeleteConfirmation(""); }} />
                </label>
                <button disabled={busy || !username || !validDirectoryPath(remotePath || ".") ||
                  !hasAuth()}
                  onClick={() => void listSftp()}>{credentialId ? "驗證憑證並讀取 SFTP 目錄" : "讀取 SFTP 目錄"}</button>
                <button disabled={busy} onClick={clearSecrets}>清除登入憑證</button>
                {listing && (
                  <div>
                    <nav aria-label="SFTP 目錄導覽" style={{display:"flex",flexWrap:"wrap",gap:4,alignItems:"center"}}>
                      {breadcrumbs(listing.relative_path).map(crumb=><button key={crumb.path}
                        aria-current={crumb.path===listing.relative_path?"page":undefined}
                        disabled={busy || !readyForTransfer() || crumb.path===listing.relative_path}
                        onClick={()=>void listSftp(crumb.path)}>{crumb.name}</button>)}
                    </nav>
                    <button disabled={busy || !readyForTransfer() || parentPath(listing.relative_path)===null}
                      onClick={()=>{const path=parentPath(listing.relative_path);if(path!==null)void listSftp(path);}}>返回上層目錄</button>
                    <p>目錄：{listing.relative_path}（{listing.entries.length} 項）</p>
                    <button disabled={busy || !readyForTransfer()} onClick={()=>void listSftp(listing.relative_path)}>重新整理目前目錄</button>
                    {listing.truncated && <p role="status">清單已截斷，最多顯示 200 項；搜尋與排序僅涵蓋已載入項目。</p>}
                    <label>搜尋目前目錄
                      <input value={fileSearch} disabled={busy} onChange={e=>setFileSearch(e.target.value)} />
                    </label>
                    <label>檔案排序
                      <select value={fileSort} disabled={busy} onChange={e=>setFileSort(e.target.value as SftpSort)}>
                        <option value="name">名稱</option><option value="size">大小</option><option value="modified">修改時間</option>
                      </select>
                    </label>
                    <button disabled={busy} aria-pressed={sortDescending}
                      onClick={()=>setSortDescending(value=>!value)}>{sortDescending?"降冪":"升冪"}</button>
                    <p>顯示 {visibleEntries(listing.entries,fileSearch,fileSort,sortDescending).length} / {listing.entries.length} 項（資料夾優先）</p>
                    <div style={{display:"grid",gap:6}}>
                      <label>新資料夾名稱
                        <input value={newDirectoryName} disabled={busy} maxLength={512}
                          onChange={e=>setNewDirectoryName(e.target.value)} placeholder="folder" />
                      </label>
                      <button disabled={busy || Boolean(entryRename) || Boolean(entryDelete) || !readyForTransfer() || !newDirectoryPath()}
                        onClick={()=>void createDirectory()}>建立資料夾</button>
                      <small>建立於目前已讀取的目錄，不覆蓋同名項目，也不自動建立多層目錄。</small>
                    </div>
                    {entryRename && <div style={{display:"grid",gap:6}}>
                      <p>重新命名：{entryRename.name}</p>
                      <label>遠端項目新名稱
                        <input value={entryRenameName} maxLength={512} disabled={busy}
                          onChange={e=>setEntryRenameName(e.target.value)} />
                      </label>
                      <button disabled={busy || !readyForTransfer() || !renameDestination()}
                        onClick={()=>void renameEntry()}>確認遠端重新命名</button>
                      <button disabled={busy} onClick={()=>{setEntryRename(null);setEntryRenameName("");}}>取消遠端重新命名</button>
                    </div>}
                    {entryDelete && <div role="group" aria-label="確認刪除遠端項目" style={{display:"grid",gap:6}}>
                      <p role="alert">永久刪除{entryDelete.is_dir ? "空資料夾" : "檔案"}：{deletePath()}。無資源回收桶，無法復原。</p>
                      <label>輸入完整相對路徑確認刪除
                        <input value={deleteConfirmation} disabled={busy} maxLength={512}
                          autoComplete="off" onChange={e=>setDeleteConfirmation(e.target.value)} />
                      </label>
                      <button disabled={busy || Boolean(chunkUpload) || !readyForTransfer() ||
                        !deletePath() || deleteConfirmation !== deletePath()}
                        onClick={()=>void deleteEntry()}>永久刪除遠端項目</button>
                      <button disabled={busy} onClick={()=>{setEntryDelete(null);setDeleteConfirmation("");}}>取消遠端刪除</button>
                    </div>}
                    <ul>
                      {visibleEntries(listing.entries,fileSearch,fileSort,sortDescending).map((entry) => (
                        <li key={entry.name} data-sftp-entry={entry.name}>
                          {entry.is_dir ? <button disabled={busy || !readyForTransfer() || !sftpChild(listing.relative_path,entry.name)}
                            onClick={()=>{const path=sftpChild(listing.relative_path,entry.name);if(path)void listSftp(path);}}>📁 {entry.name}</button>
                            : <span>📄 {entry.name}</span>}
                          <small style={{display:"block",overflowWrap:"anywhere"}}>大小：{entry.is_dir?"—":formatSftpSize(entry.size)}｜修改時間：{formatSftpModified(entry.modified)}</small>
                          <button disabled={busy || !readyForTransfer() || Boolean(chunkUpload) || Boolean(entryDelete)}
                            onClick={()=>{setEntryRename({parent:listing.relative_path,name:entry.name,is_dir:entry.is_dir});setEntryRenameName(entry.name);}}>重新命名遠端項目</button>
                          <button disabled={busy || !readyForTransfer() || Boolean(chunkUpload) || Boolean(entryRename)}
                            onClick={()=>{setEntryDelete({parent:listing.relative_path,name:entry.name,is_dir:entry.is_dir});setDeleteConfirmation("");}}>刪除遠端項目</button>
                          {!entry.is_dir && (
                            <button disabled={busy || !readyForTransfer() ||
                              !sftpChild(listing.relative_path,entry.name) || !downloadMode(entry.size)}
                              onClick={() => {
                                const path = sftpChild(listing.relative_path,entry.name);
                                const mode = downloadMode(entry.size);
                                if (!path || !mode) return;
                                if (mode === "chunked") void downloadByRanges(path);
                                else void downloadFile(path);
                              }}>{downloadMode(entry.size)==="chunked"?"分段下載":"下載"}</button>
                          )}
                        </li>
                      ))}
                    </ul>
                  </div>
                )}
                <div style={{ display: "grid", gap: 8 }}>
                  <h4>SFTP 安全上傳（不覆蓋）</h4>
                  <small>選擇新檔案時預設使用目前已讀取目錄；未讀取目錄時使用家目錄。已選定的上傳路徑不會因導覽而自動改變。</small>
                  <label>
                    選擇檔案（單檔最多 32 MiB）
                    <input key={filePickerKey} type="file" disabled={busy || chunkUpload !== null}
                      onChange={(event) => {
                        const file = event.target.files?.[0] || null;
                        setUploadFile(file);
                        setUploadPath(file ? sftpChild(listing?.relative_path ?? ".",file.name) || "" : "");
                      }} />
                  </label>
                  <label>
                    遠端相對檔名（同名檔案會拒絕）
                    <input value={uploadPath} disabled={busy || chunkUpload !== null}
                      onChange={(event) => setUploadPath(event.target.value)}
                      placeholder="notes.txt" />
                  </label>
                  {uploadFile && <p>已選擇：{uploadFile.name}（{formatSftpSize(uploadFile.size)}）</p>}
                  {uploadFile && !selectedUploadMode && <p role="alert">{uploadFile.size===0?"不支援空檔案上傳。":uploadFile.size>MAX_TRANSFER_BYTES?"檔案超過 32 MiB 上限。":"請輸入有效的遠端相對檔名。"}</p>}
                  <label><input type="checkbox" checked={preferResumable} disabled={busy || chunkUpload!==null}
                    onChange={event=>setPreferResumable(event.target.checked)} /> 小檔案也使用可續傳模式</label>
                  {selectedUploadMode && <small>傳輸方式：{selectedUploadMode==="single"?"單次上傳（SHA-256 校驗）":"分段上傳（256 KiB，可續傳）"}</small>}
                  <button disabled={busy || !readyForTransfer() || !selectedUploadMode}
                    onClick={() => {if(selectedUploadMode==="single") void uploadSelected(); else if(selectedUploadMode==="chunked") void uploadByChunks();}}>
                    {chunkUpload ? "查詢進度並續傳" : "上傳新檔案"}
                  </button>
                  {chunkUpload && <p>暫存上傳：{chunkUpload.path}，已確認 {chunkProgress}%</p>}
                  {chunkUpload && <button disabled={busy || !readyForTransfer()}
                    onClick={async()=>{if(await confirm("確定放棄上傳並清理遠端暫存檔？",{title:"放棄暫存上傳",detail:chunkUpload.path,confirmLabel:"確認放棄",danger:true}))void abortChunkUpload();}}>
                    放棄上傳並刪除遠端暫存檔
                  </button>}
                  <h4>找回或清理未完成上傳</h4>
                  <p>重新輸入或選取 SSH 憑證後，可搜尋本帳號的上傳紀錄。</p>
                  <button disabled={busy || !readyForTransfer()}
                    onClick={() => void listPendingUploads()}>
                    查看本 SSH 帳號的未完成上傳
                  </button>
                  {pendingUploads.length > 0 && (
                    <ul>
                      {pendingUploads.map(pending => (
                        <li key={pending.upload_id}>
                          <span>{pending.relative_path}，已確認 {pending.offset} / {pending.total_bytes} bytes
                            {pending.expires_in_seconds === 0 ? "（逾期）" : ""}
                          </span>
                          <button disabled={busy || !readyForTransfer()}
                            onClick={() => void removePendingUpload(pending)}>
                            清理此暫存檔
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                  <p>Rust 重啟後仍可從 SQLite 找回進度。請重新選取原始檔案、相同目的路徑及 SSH 憑證。</p>
                  {!chunkUpload && <button disabled={busy || !readyForTransfer() || !selectedUploadMode}
                    onClick={()=>void recoverChunkUpload()}>
                    登入 SSH 並搜尋可續傳的暫存上傳
                  </button>}
                </div>
              </div>
            </>
          )}
        </>
      )}
      {message && <p role="status">{message}</p>}
    </section>
  );
}
