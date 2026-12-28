import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createRegistry} from '../src/lib/nativeCliTerminal.mjs';
test('projection is explicit, exclusive, revoked on disconnect and never retargeted',()=>{
 const r=createRegistry();let connected=true, active=true, mounts=0, restores=0;
 const rec={ready:()=>connected&&active, capture:()=>{const id=connected;return ()=>id&&connected;}, mount:()=>{mounts++;return ()=>restores++;}};
 const a=r.register('a',rec);let revoked=0;
 assert.equal(mounts,0);assert.equal(r.open('other',{},()=>{}),null);
 const close=r.open('a',{},()=>revoked++);assert.ok(close);assert.equal(mounts,1);
 assert.equal(r.open('a',{},()=>{}),null);
 connected=false;a.changed();assert.equal(restores,1);assert.equal(revoked,1);
 connected=true;a.changed();assert.equal(mounts,1);close();assert.equal(restores,1);
 const again=r.open('a',{},()=>revoked++);active=false;a.changed();assert.equal(restores,2);
 again();a.close();assert.equal(r.available('a'),false);
});
test('stale unregistration never detaches replacement terminal; registration has no input API',()=>{
 const r=createRegistry();let restored=0;
 const rec={ready:()=>true,capture:()=>()=>true,mount:()=>()=>restored++};
 const a=r.register('x',rec);r.open('x',{},()=>{});const b=r.register('x',rec);
 assert.equal(restored,1);a.close();assert.equal(r.available('x'),true);
 assert.deepEqual(Object.keys(b).sort(),['changed','close']);b.close();
});

import {nativeLaunchHint} from '../src/lib/nativeCliTerminal.mjs';
const flags=' --sandbox read-only --ask-for-approval on-request';
const win={provider:'codex',available:false,native_codex_home:"C:\\Users\\O'Neil\\.codex",
 native_project:"C:\\Users\\O'Neil\\WinkTerm-chat", candidates:["C:\\Users\\O'Neil\\AppData\\Local\\Programs\\OpenAI\\Codex\\bin\\codex.exe"]};
test('fresh desktop inventory: unverified isolated adapter does not hide its detected official native Codex executable',()=>{
 const h=nativeLaunchHint(win);
 assert.equal(h.shell,'CMD');
 assert.equal(h.command,`set "CODEX_HOME=${win.native_codex_home}" && "${win.candidates[0]}"`+flags+` -C "${win.native_project}"`);
 assert.equal(nativeLaunchHint({...win,available:true,path:'\\\\?\\'+win.candidates[0]}).command,h.command);
 assert.match(nativeLaunchHint(win,'D:\\work area\\demo').command,/-C "D:\\work area\\demo"$/);
});
test('no generated Windows command for an absent or unquotable workspace or home',()=>{
 for(const project of ['', 'relative', 'C:\\', 'C:\\work\\..\\data', 'C:\\work\\%TEMP%', 'C:\\a!b','C:\\bad" & whoami', 'C:\\work\\x\n', 'C:\\aux', 'C:\\trail.']){
  assert.equal(nativeLaunchHint(win,project).command,'',project);
 }
 assert.equal(nativeLaunchHint({...win,native_codex_home:'C:\\x%USER%\\.codex'}).command,'');
 assert.equal(nativeLaunchHint({...win,candidates:["C:\\unverified\\codex.exe"]}).command,'');
});
test('POSIX verified path quoting and conservative PATH fallback',()=>{
 assert.equal(nativeLaunchHint({available:true,path:"/Users/o'neil/bin/codex"}).command,"'/Users/o'\\''neil/bin/codex'"+flags);
 for(const path of ['codex','/tmp/code\nx/codex','/tmp/codex.exe','/tmp/evil/codex\u202e']){
  assert.equal(nativeLaunchHint({available:true,path}).command,'codex'+flags);
 }
 assert.equal(nativeLaunchHint({available:false,path:'/old/bin/codex'}).command,'codex'+flags);
});
test('Windows Cursor detected .cmd is quoted for its actual shell, never executed',()=>{
 const row={provider:'cursor',native_terminal_available:true,available:false,candidates:["C:\\Users\\O'Neil\\AppData\\Local\\cursor-agent\\agent.cmd"]};
 const home="C:\\Users\\O'Neil",local=home+'\\AppData\\Local',app=home+'\\AppData\\Roaming';
 row.native_cursor_profile={home,local_app_data:local,app_data:app};
 assert.equal(nativeLaunchHint(row).command,'"%ComSpec%" /d /v:off /s /c "set "HOME='+home+'" && set "USERPROFILE='+home+'" && set "APPDATA='+app+'" && set "LOCALAPPDATA='+local+'" && "'+row.candidates[0]+'""');
 assert.equal(nativeLaunchHint(row).shell,'CMD');
 assert.equal(nativeLaunchHint({...row,native_cursor_profile:null}).command,'');
 for(const path of ['C:\\evil\\agent.cmd','C:\\Users\\A\\AppData\\Local\\cursor-agent\\agent.ps1','\\\\host\\share\\agent.cmd','C:\\Users\\A\\AppData\\Local\\cursor-agent\\agent.cmd;evil','C:\\Users\\A%X%\\AppData\\Local\\cursor-agent\\agent.cmd']){
  assert.equal(nativeLaunchHint({...row,candidates:[path]}).command,'');
 }
});

test('default Windows CMD passes the displayed native Codex command verbatim to a synthetic CLI', {skip:process.platform!=='win32'}, async t=>{
 const {mkdtempSync,mkdirSync,writeFileSync,rmSync}=await import('node:fs');
 const {join}=await import('node:path');const {tmpdir}=await import('node:os');
 const {spawnSync}=await import('node:child_process');
 const root=mkdtempSync(join(tmpdir(),"WinkTerm O'Neil (fixture) "));
 t.after(()=>rmSync(root,{recursive:true,force:true}));
 const work=join(root,'project files'),home=join(root,'.codex'),exe=join(root,'codex.exe');
 mkdirSync(work);mkdirSync(home);
 const src=join(root,'fixture.rs');
 writeFileSync(src,'fn main(){println!("FIXTURE_HOME:{}",std::env::var("CODEX_HOME").unwrap());for a in std::env::args().skip(1){println!("FIXTURE_ARG:{}",a);}}');
 const build=spawnSync('rustc',['--edition=2021',src,'-o',exe],{encoding:'utf8'});
 assert.equal(build.status,0,build.stderr);
 const command=nativeLaunchHint({available:true,path:exe,native_codex_home:home},work).command;
 assert.ok(command);
 const run=spawnSync(process.env.ComSpec,['/d','/q','/v:off'],{cwd:root,encoding:'utf8',
   input:command+' login status\r\nexit /b %ERRORLEVEL%\r\n'});
 assert.equal(run.status,0,run.stderr);
 assert.deepEqual(Array.from(run.stdout.matchAll(/FIXTURE_(?:HOME|ARG):[^\r\n]*/g),m=>m[0]),
  ['FIXTURE_HOME:'+home,...['--sandbox','read-only','--ask-for-approval','on-request','-C',work,'login','status'].map(s=>'FIXTURE_ARG:'+s)]);
});
test('actual Windows default CMD uses Cursor profile paths only inside manually launched child', {skip:process.platform!=='win32'}, async t=>{
 const {mkdtempSync,mkdirSync,writeFileSync,rmSync}=await import('node:fs');
 const {join}=await import('node:path');const {tmpdir}=await import('node:os');
 const {spawnSync}=await import('node:child_process');
 const home=mkdtempSync(join(tmpdir(),"WinkTerm O'Neil (fixture) "));
 t.after(()=>rmSync(home,{recursive:true,force:true}));
 const local=join(home,'Local Apps'),app=join(home,'Roaming Apps'),dir=join(local,'cursor-agent'),path=join(dir,'agent.cmd');
 mkdirSync(dir,{recursive:true});mkdirSync(app);
 writeFileSync(path,'@echo off\r\necho F_HOME:%HOME%\r\necho F_USER:%USERPROFILE%\r\necho F_LOCAL:%LOCALAPPDATA%\r\necho F_APP:%APPDATA%\r\n');
 const hint=nativeLaunchHint({provider:'cursor',native_terminal_available:true,candidates:[path],
   native_cursor_profile:{home,local_app_data:local,app_data:app}}).command;
 assert.ok(hint);
 const run=spawnSync(process.env.ComSpec,['/d','/q','/v:off'],{cwd:home,encoding:'utf8',env:{...process.env,HOME:'fixture-private'},
   input:hint+'\r\necho F_PARENT:%HOME%\r\nexit\r\n'});
 assert.equal(run.status,0,run.stderr);
 for(const marker of ['F_HOME:'+home,'F_USER:'+home,'F_LOCAL:'+local,'F_APP:'+app,'F_PARENT:fixture-private'])
   assert.ok(run.stdout.includes(marker),marker);
});
