import test from "node:test";
import assert from "node:assert/strict";
import { confirmationWords, confirmationScopeMatches } from "../src/lib/confirmationPolicy.ts";
test("confirmation prefers safe cancel and supports current UI languages",()=>{
 assert.deepEqual(confirmationWords("zh"),{title:"確認操作",ok:"確認",cancel:"取消"});
 assert.deepEqual(confirmationWords("fr"),{title:"Confirmer l’action",ok:"Confirmer",cancel:"Annuler"});
 assert.deepEqual(confirmationWords("en"),{title:"Confirm action",ok:"Confirm",cancel:"Cancel"});
});
test("approval cannot transfer to another backend/account, route or expired owner",()=>{
 const scope={origin:"http://127.0.0.1:8080",href:"http://127.0.0.1:8080/",backend:"",access:"fixture"};
 assert.equal(confirmationScopeMatches(scope,{...scope},true),true);
 for(const key of Object.keys(scope))assert.equal(confirmationScopeMatches(scope,{...scope,[key]:"changed"},true),false,key);
 assert.equal(confirmationScopeMatches(scope,scope,false),false);
});
