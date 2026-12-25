// User-launched POSIX foreground helper. Never execute or paste automatically.
// The short-lived one-time token is entered separately, never in argv/history.
// Static payload lives in backend-rust/src/shared_pty_helper.py; test verifies this hash.
export const helperDigest = "83a8f3bfed452a8c5dc90464b1e7c6d24ff090678f839a7a335ec4dea217fb03";
const LOADER = 'import sys,http.client as h,hashlib as k;c=h.HTTPConnection("127.0.0.1",int(sys.argv[1]),timeout=3);c.request("GET","/api/shared-pty/bootstrap");r=c.getresponse();b=r.read(16385);c.close();(r.status==200 and len(b)<=16384 and k.sha256(b).hexdigest()=="' + helperDigest + '") or sys.exit("WinkTerm: helper verification failed; do not enter token");exec(compile(b,"<WinkTerm shared helper>","exec"))';
const quote = text => "'" + text.replace(/'/g, "'\\''") + "'";
export function helperCommand(base, id, token, nonce) {
  const match = typeof base === "string" && /^http:\/\/127\.0\.0\.1:([1-9][0-9]{0,4})$/.exec(base);
  if (!match || Number(match[1]) > 65535 || typeof id !== "string" || !/^[0-9a-f]{32}$/.test(id) || typeof token !== "string" || !/^[0-9a-f]{64}$/.test(token) || typeof nonce !== "string" || !/^[0-9a-f]{32}$/.test(nonce)) throw new Error("Invalid shared helper scope");
  return "python3 -I -S -B -c " + quote(LOADER) + " " + [match[1], id, nonce].map(quote).join(" ");
}
