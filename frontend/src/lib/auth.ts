/** Browser cookie sessions expose only a non-secret generation marker.
 * Cross-origin native clients use an in-memory short-lived session bearer.
 * No credential is persisted in localStorage/sessionStorage. */
const OLD_STORAGE = "winkterm-access-key";
let current = "";
export function discardLegacyAccessKey():void {
  if(typeof window!=="undefined")try { localStorage.removeItem(OLD_STORAGE); }catch{}
}
export function getAccessKey():string { return current; }
export function setAccessKey(value:string):void {
  discardLegacyAccessKey();
  current=value;
}
export function clearAccessKey():void {
  discardLegacyAccessKey();
  current="";
}
export function browserSessionMarker(value:unknown):value is string {
  return typeof value==="string" && /^winkterm-session-id-[0-9a-f]{32}$/.test(value);
}
export function bearerSession(value:unknown):value is string {
  return typeof value==="string" && /^winkterm-session-token-[0-9a-f]{64}$/.test(value);
}
