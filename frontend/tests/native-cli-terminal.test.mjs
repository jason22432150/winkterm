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
