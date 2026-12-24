import test from "node:test";
import assert from "node:assert/strict";
import { normalizeBackendUrl } from "../src/lib/backend.ts";

test("native Rust origin accepts only exact HTTPS; legacy HTTP remains unchanged", () => {
  assert.equal(normalizeBackendUrl("http://192.0.2.1:8000"), "http://192.0.2.1:8000");
  assert.equal(normalizeBackendUrl("https://host.example:8443/", true), "https://host.example:8443");
  for (const bad of ["http://192.0.2.1:8000", "http://127.0.0.1", "https://a.example/path", "https://a.example/?x", "https://u:p@a.example", "https://a.example/#x"])
    assert.throws(() => normalizeBackendUrl(bad, true));
});

import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:https";
import { once } from "node:events";

test("trusted TLS fixture: anonymous health, exact CORS, no forwarded API key or login body on redirect", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "winkterm-tls-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const cert = join(dir, "cert.pem"), key = join(dir, "key.pem");
  execFileSync("openssl", ["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",key,"-out",cert], {stdio:"ignore"});
  const tls = {cert:readFileSync(cert), key:readFileSync(key)};
  const traffic = [], sink = [];
  const target = createServer(tls, (req,res) => {sink.push(req.url);res.end("unexpected");});
  target.listen(0,"127.0.0.1"); await once(target,"listening"); t.after(() => target.close());
  const targetOrigin = "https://127.0.0.1:" + target.address().port;
  let healthMode = "rust";
  const server = createServer(tls, (req,res) => {
    const chunks=[];
    req.on("data",v=>chunks.push(v));
    req.on("end",()=>{
      const body=Buffer.concat(chunks).toString();
      traffic.push({path:req.url,key:req.headers["x-access-key"],cookie:req.headers.cookie,body});
      if(req.headers.origin==="https://localhost") res.setHeader("access-control-allow-origin","https://localhost");
      if(req.method==="OPTIONS") {
        res.setHeader("access-control-allow-methods","GET,POST");
        res.setHeader("access-control-allow-headers","content-type,x-access-key");
        res.writeHead(204);res.end();return;
      }
      if(req.url==="/api/redirect" || req.url==="/health" && healthMode==="redirect"){
        res.writeHead(307,{location:targetOrigin+"/capture"});res.end();return;
      }
      if(req.url==="/health-mode/legacy") healthMode="legacy";
      if(req.url==="/health-mode/redirect") healthMode="redirect";
      res.setHeader("content-type","application/json");
      res.end(JSON.stringify(req.url==="/health" ? (healthMode==="legacy"?{status:"ok",version:"0.4"}:{status:"ok",engine:"rust"}) : {ok:true}));
    });
  });
  server.listen(0,"127.0.0.1"); await once(server,"listening"); t.after(() => server.close());
  const origin = "https://127.0.0.1:" + server.address().port;
  const child = spawn(process.execPath, ["--experimental-strip-types", "--input-type=module", "-e", `
    import assert from "node:assert/strict";
    import axios from "axios";
    import {verifyAndroidBackend,androidRequestPolicy} from "./src/lib/backend.ts";
    const origin=process.argv[1], target=process.argv[2];
    const key="disposable-android-fixture-key";
    assert.throws(()=>androidRequestPolicy(origin,origin,"/api/auth/status"));
    let current=origin;
    await verifyAndroidBackend(origin,()=>current);
    const opts=androidRequestPolicy(origin,origin,"/api/redirect");
    const r=await axios.post(origin+"/api/auth/login",{key},{...opts,headers:{"X-Access-Key":key,Origin:"https://localhost"}});
    assert.equal(r.status,200);
    assert.equal(r.headers["access-control-allow-origin"],"https://localhost");
    await assert.rejects(axios.post(origin+"/api/redirect",{key},{...opts,headers:{"X-Access-Key":key,Origin:"https://localhost"}}));
    assert.throws(()=>androidRequestPolicy(target,origin,"/api/auth/status"));
    assert.throws(()=>androidRequestPolicy(origin,origin,target+"/api/auth/status"));
    assert.throws(()=>androidRequestPolicy(origin,origin,"/api/../health"));
    const cors=await fetch(origin+"/api/auth/login",{method:"OPTIONS",headers:{Origin:"https://localhost","Access-Control-Request-Method":"POST","Access-Control-Request-Headers":"x-access-key,content-type"}});
    assert.equal(cors.headers.get("access-control-allow-origin"),"https://localhost");
    const bad=await fetch(origin+"/api/auth/login",{method:"OPTIONS",headers:{Origin:"https://localhost.evil","Access-Control-Request-Method":"POST"}});
    assert.equal(bad.headers.get("access-control-allow-origin"),null);
    await fetch(origin+"/health-mode/legacy");
    await assert.rejects(verifyAndroidBackend(origin,()=>current));
    assert.throws(()=>androidRequestPolicy(origin,origin,"/api/auth/status"));
    await fetch(origin+"/health-mode/redirect");
    await assert.rejects(verifyAndroidBackend(origin,()=>current));
  `, origin, targetOrigin], {cwd:new URL("../",import.meta.url),env:{...process.env,NODE_EXTRA_CA_CERTS:cert},stdio:["ignore","pipe","pipe"]});
  let stderr="";child.stderr.on("data",b=>stderr+=b);child.stdout.resume();
  const [code]=await once(child,"exit");
  assert.equal(code,0,stderr);
  assert.equal(sink.length,0);
  assert.equal(traffic.filter(x=>x.path==="/health").every(x=>!x.key&&!x.cookie&&!x.body),true);
  assert.equal(traffic.filter(x=>x.path==="/api/redirect").length,1);
  assert.equal(traffic.find(x=>x.path==="/api/redirect").key,"disposable-android-fixture-key");
});

import { createServer as createTCPServer } from "node:net";
import { request as httpRequest } from "node:http";

test("optional real Rust daemon via trusted local TLS proxy enforces exact Android origin", {skip:!process.env.WINKTERM_ANDROID_REAL_BACKEND}, async t=>{
  const bin=process.env.WINKTERM_ANDROID_REAL_BACKEND;
  const dir=mkdtempSync(join(tmpdir(),"winkterm-rust-android-"));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  const cert=join(dir,"cert.pem"), key=join(dir,"key.pem");
  execFileSync("openssl",["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",key,"-out",cert],{stdio:"ignore"});
  const reserve=createTCPServer();
  reserve.listen(0,"127.0.0.1"); await once(reserve,"listening");
  const port=reserve.address().port;
  await new Promise(resolve=>reserve.close(resolve));
  const fixtureKey="android-real-backend-fixture-key";
  const backend=spawn(bin,[],{cwd:dir,env:{PATH:process.env.PATH||"/usr/bin:/bin",HOME:dir,WINKTERM_BIND:"127.0.0.1:"+port,WINKTERM_ALLOWED_ORIGINS:"https://localhost",WINKTERM_WEB_ACCESS_KEY:fixtureKey,WINKTERM_DB_PATH:join(dir,"db.sqlite3")},stdio:"ignore"});
  t.after(()=>{backend.kill();});
  let ready=false;
  for(let i=0;i<80;i++){
    try{const r=await fetch("http://127.0.0.1:"+port+"/health"); if(r.ok && (await r.json()).engine==="rust"){ready=true;break;}}catch{}
    await new Promise(r=>setTimeout(r,100));
  }
  assert.ok(ready,"isolated Rust daemon did not start");
  const proxy=createServer({cert:readFileSync(cert),key:readFileSync(key)},(req,res)=>{
    const upstream=httpRequest({hostname:"127.0.0.1",port,path:req.url,method:req.method,headers:req.headers},r=>{
      res.writeHead(r.statusCode,r.headers);r.pipe(res);
    });
    upstream.on("error",()=>{res.writeHead(502);res.end();});
    req.pipe(upstream);
  });
  proxy.listen(0,"127.0.0.1");await once(proxy,"listening");t.after(()=>proxy.close());
  const origin="https://127.0.0.1:"+proxy.address().port;
  const child=spawn(process.execPath,["--experimental-strip-types","--input-type=module","-e",`
    import assert from "node:assert/strict";
    import axios from "axios";
    import {verifyAndroidBackend,androidRequestPolicy} from "./src/lib/backend.ts";
    const origin=process.argv[1], key="android-real-backend-fixture-key";
    await verifyAndroidBackend(origin,()=>origin);
    const status=await axios.get(origin+"/api/auth/status",{...androidRequestPolicy(origin,origin,"/api/auth/status"),headers:{Origin:"https://localhost"}});
    assert.equal(status.data.authenticated,false);
    assert.equal(status.headers["access-control-allow-origin"],"https://localhost");
    const login=await axios.post(origin+"/api/auth/login",{key},{...androidRequestPolicy(origin,origin,"/api/auth/login"),headers:{Origin:"https://localhost"}});
    assert.equal(login.data.success,true);
    const authorized=await axios.get(origin+"/api/auth/status",{...androidRequestPolicy(origin,origin,"/api/auth/status"),headers:{Origin:"https://localhost","X-Access-Key":key}});
    assert.equal(authorized.data.authenticated,true);
    for(const [value,allowed] of [["https://localhost",true],["https://localhost.example",false],["http://localhost",false]]){
      const cors=await fetch(origin+"/api/auth/ws-ticket",{method:"OPTIONS",headers:{Origin:value,"Access-Control-Request-Method":"POST","Access-Control-Request-Headers":"x-access-key,content-type"}});
      assert.equal(cors.headers.get("access-control-allow-origin"),allowed?value:null);
    }
    // Issue only a chat ticket; do not open a PTY or connect to any remote service.
    const ticket=await axios.post(origin+"/api/auth/ws-ticket",{session_id:"chat",terminal_type:"chat"},{...androidRequestPolicy(origin,origin,"/api/auth/ws-ticket"),headers:{Origin:"https://localhost","X-Access-Key":key}});
    assert.equal(ticket.data.expires_in_seconds,30);
  `,origin],{cwd:new URL("../",import.meta.url),env:{...process.env,NODE_EXTRA_CA_CERTS:cert},stdio:["ignore","pipe","pipe"]});
  let stderr="";child.stderr.on("data",b=>stderr+=b);child.stdout.resume();
  const [code]=await once(child,"exit");
  assert.equal(code,0,stderr);
});
