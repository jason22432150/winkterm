import test from "node:test";
import assert from "node:assert/strict";
import {validDirectoryPath,sftpChild,breadcrumbs,parentPath,visibleEntries,formatSftpSize,formatSftpModified,uploadMode,downloadMode} from "../src/components/RustSSHPanel/sftpNavigation.ts";
test("relative navigation and exact existing names",()=>{
  assert.equal(sftpChild(".","folder"),"folder");
  assert.equal(sftpChild("folder"," 中文 "), "folder/ 中文 ");
  assert.equal(parentPath("folder/child"),"folder");
  assert.equal(parentPath("folder"),".");
  assert.equal(parentPath("."),null);
  assert.deepEqual(breadcrumbs("a/b").map(x=>x.path),[".","a","a/b"]);
  for(const path of ["","/etc","../x","x//y","x/./y","x\\y","C:x",".WINKTERM-UPLOAD-a","a\n","a/..","x/".repeat(32)+"a","中".repeat(171)]) assert.equal(validDirectoryPath(path),false,path);
  for(const name of ["",".","..","a/b",".winkterm-upload-a"])assert.equal(sftpChild("a",name),null);
  assert.deepEqual(breadcrumbs("../bad"),[]);
});
test("filters loaded rows, directories first, missing metadata last, source immutable",()=>{
  const entries=[{name:"A.txt",is_dir:false,size:12,modified:30},{name:"folder",is_dir:true,size:999},
    {name:"B.txt",is_dir:false,size:2,modified:10},{name:"C.txt",is_dir:false,size:null}];
  const names=(q,s,d)=>visibleEntries(entries,q,s,d).map(x=>x.name);
  assert.deepEqual(names("","size",false),["folder","B.txt","A.txt","C.txt"]);
  assert.deepEqual(names("","size",true),["folder","A.txt","B.txt","C.txt"]);
  assert.deepEqual(names(".TXT","modified",false),["B.txt","A.txt","C.txt"]);
  assert.deepEqual(names("not-found","name",false),[]);
  assert.equal(entries[0].name,"A.txt");
  assert.equal(formatSftpSize(0),"0 B");
  assert.equal(formatSftpSize(1024),"1.0 KiB");
  assert.equal(formatSftpSize(null),"—");
  assert.equal(formatSftpModified(Number.MAX_SAFE_INTEGER),"—");
  assert.notEqual(formatSftpModified(0),"—");
});

test("one upload entry selects bounded mode and exact relative destination",()=>{
  const mib=1024*1024;
  assert.equal(uploadMode(1,"a"),"single");
  assert.equal(uploadMode(mib,"a"),"single");
  assert.equal(uploadMode(mib+1,"a"),"chunked");
  assert.equal(uploadMode(32*mib,"dir/a"),"chunked");
  assert.equal(uploadMode(1,"a",true),"chunked");
  for(const size of [0,-1,NaN,1.5,32*mib+1])assert.equal(uploadMode(size,"a"),null);
  for(const path of [".","","../a","/a","a//b",".winkterm-upload-x"])assert.equal(uploadMode(1,path),null);
  assert.equal(downloadMode(0),"single");
  assert.equal(downloadMode(null),"single");
  assert.equal(downloadMode(mib),"single");
  assert.equal(downloadMode(mib+1),"chunked");
  assert.equal(downloadMode(32*mib+1),null);
  assert.equal(downloadMode(-1),null);
});
