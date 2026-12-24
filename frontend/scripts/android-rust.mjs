import { createHash } from "node:crypto";
import { readFileSync, existsSync, mkdirSync, copyFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
const root = fileURLToPath(new URL("../", import.meta.url));
const sha = createHash("sha256").update(readFileSync(new URL("../android/gradle/wrapper/gradle-wrapper.jar", import.meta.url))).digest("hex");
// Official Gradle release checksums: https://gradle.org/release-checksums/
if (sha !== "7d3a4ac4de1c32b59bc6a4eb8ecb8e612ccd0cf1ae1e99f66902da64df296172") throw new Error("Gradle wrapper JAR checksum mismatch");
const env = { ...process.env, NEXT_TELEMETRY_DISABLED:"1" };
if (process.argv.includes("--rust")) {
  for (const name of [".env", ".env.local", ".env.production", ".env.production.local"]) {
    if(existsSync(new URL("../"+name,import.meta.url))) throw new Error("Use a clean checkout without frontend .env files for the Rust Android test build");
  }
  Object.assign(env,{NEXT_PUBLIC_RUST_ANDROID:"1",NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH:"1",NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC:"1"});
  delete env.NEXT_PUBLIC_API_URL; delete env.NEXT_PUBLIC_WS_URL;
} else {
  // Preserve the ordinary Android client and its legacy HTTPS backend flow.
  delete env.NEXT_PUBLIC_RUST_ANDROID;
}
function run(command,args,cwd=root) {
  const result=spawnSync(command,args,{cwd,env,stdio:"inherit"});
  if (result.error) throw result.error;
  if (result.status!==0) process.exit(result.status||1);
}
run(process.execPath, ["node_modules/next/dist/bin/next","build"]);
// Preserve original notices inside the native static assets.
mkdirSync(new URL("../out/notices/",import.meta.url),{recursive:true});
copyFileSync(new URL("../../LICENSE",import.meta.url),new URL("../out/notices/LICENSE",import.meta.url));
copyFileSync(new URL("../../LICENSES/MIT-prior-contributions.txt",import.meta.url),new URL("../out/notices/MIT-prior-contributions.txt",import.meta.url));
run(process.execPath, ["node_modules/@capacitor/cli/bin/capacitor","sync","android"]);
if(process.argv.includes("--apk")){
  const cwd=fileURLToPath(new URL("../android/",import.meta.url));
  if(process.platform==="win32") run("cmd.exe",["/d","/c","gradlew.bat","assembleDebug"],cwd);
  else run("bash",["gradlew","assembleDebug"],cwd);
}
