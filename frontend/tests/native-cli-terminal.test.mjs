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

test('show verified Windows or POSIX launch path, without trusting controls, aliases, or option injection',async()=>{
 const {nativeLaunchHint}=await import('../src/lib/nativeCliTerminal.mjs');
 const flags=' --sandbox read-only --ask-for-approval untrusted';
 assert.equal(nativeLaunchHint({available:true,path:"C:\\Users\\O'Neil\\codex.exe"}).command,"& 'C:\\Users\\O''Neil\\codex.exe'"+flags);
 assert.equal(nativeLaunchHint({available:true,path:"/Users/o'neil/bin/codex"}).command,"'/Users/o'\\''neil/bin/codex'"+flags);
 for(const path of ['codex','/tmp/code\\nx/codex','/tmp/codex.exe','C:\\x\\codex.cmd','\\\\host\\tool\\codex.exe','/tmp/evil/codex\u202e']){
    assert.equal(nativeLaunchHint({available:true,path}).command,'codex'+flags);
 }
 assert.equal(nativeLaunchHint({available:false,path:'/old/bin/codex'}).command,'codex'+flags);
});

test('Windows Cursor metadata only yields a safely quoted native-shell launcher',async()=>{
 const {nativeLaunchHint}=await import('../src/lib/nativeCliTerminal.mjs');
 const row={provider:'cursor',native_terminal_available:true,available:false,candidates:["C:\\Users\\O'Neil\\AppData\\Local\\cursor-agent\\agent.cmd"]};
 assert.equal(nativeLaunchHint(row).command,"& 'C:\\Users\\O''Neil\\AppData\\Local\\cursor-agent\\agent.cmd'");
 assert.equal(nativeLaunchHint(row).shell,'PowerShell');
 for(const path of ['C:\\evil\\agent.cmd','C:\\Users\\A\\AppData\\Local\\cursor-agent\\agent.ps1','\\\\host\\share\\agent.cmd','C:\\Users\\A\\AppData\\Local\\cursor-agent\\agent.cmd;evil','C:\\Users\\A\\AppData\\Local\\cursor-agent\\agent.cmd\u202e']){
  assert.equal(nativeLaunchHint({...row,candidates:[path]}).command,'agent');
 }
 assert.equal(nativeLaunchHint({...row,candidates:[]}).command,'agent');
});
