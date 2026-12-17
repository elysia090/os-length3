// The single-task profile can look up ordinary files. It consults
// the same mount walk, credentials, open descriptions, metadata encoder
// and root as the rest of TSLinux. Opening a DSO is not an execute grant.
import {MAY, may} from './cred.ts';
import {making,owned,writable} from './file-creation.ts';
import {ReadLifetimeError} from './read-lifetime.ts';
import {Description} from './fd.ts';
import {copyCount, fileControl, regularFile, regularTransfer} from './regular-io.ts';
import {at, look, cwdBytes, statBytes, type PathOwner} from './file-lookup.ts';
import {Dir, E, ending, File, FsError, Link, MNT, WALK, pathOf, type Entry, type Mount} from './fs.ts';
import type {MappedSyscall} from '../../sods/userspace.mjs';
import type {MappedUserMemory} from './mapped-vm.ts';

const fdno=(fd:bigint)=>Number(BigInt.asIntN(32,fd));
const fail=(errno:number):never=>{throw new FsError(errno);};
const cwd=-100n;
export function regularPathCall(p:PathOwner & {readonly fs:PathOwner['fs'] & {readonly umask:number}}, user:MappedUserMemory, call:MappedSyscall): bigint {
  const [a,b,c,d] = call.args,nr=fdno(call.number);
  function text(ptr:bigint):string { return ptr < 0n || ptr>=1n<<32n ? fail(E.FAULT) : user.cstring(Number(ptr)); }
  function copy(ptr:bigint,bytes:Uint8Array) {
    if (ptr < 0n || ptr >= 1n<<32n) fail(E.FAULT);
    user.copyOut(Number(ptr),bytes);
  }
  const desc=(fd:bigint)=>p.fds.get(fdno(fd))??fail(E.BADF);
  function stat(ptr:bigint,node:Entry,mount:Mount|null) { copy(ptr,statBytes(p.cred,node,mount));return 0n; }
  if (nr===79) {
    const bytes=cwdBytes(p);
    if (BigInt(bytes.length)>b) fail(E.RANGE);
    copy(a,bytes);return BigInt(bytes.length);
  }
  if (nr===72) {
    const fd=fdno(a), common=fileControl(p.fds,fd,desc(a),fdno(b),Number(BigInt.asIntN(64,c)));
    return common===undefined ? fail(E.INVAL) : BigInt(common);
  }
  if (nr===16) { const x=desc(a); if (x.kind==='file' || x.kind==='dir') return fail(E.NOTTY); fail(E.OPNOTSUPP); }
  if (nr===20) { // A private owned vector snapshot and one write/offset update.
    const x=desc(a), count=fdno(c);
    if (count<0 || count>1024) fail(E.INVAL);
    if (x.flags & 0x200000 || !(x.flags&3) || (x.flags&3)===3) fail(E.BADF);
    const file=regularFile(x), transfer=regularTransfer(p,fdno(a),x,file,user.check);
    if (!count) return 0n;
    if (b>=1n<<32n) fail(E.FAULT);
    const vectors=user.copyIn(Number(b),16*count), view=new DataView(vectors.buffer);
    const segments:Uint8Array[]=[]; let n=0;
    for (let i=0;i<count;++i) {
      const ptr=view.getBigUint64(i*16,true), size=view.getBigUint64(i*16+8,true);
      if (size>(1n<<63n)-1n) fail(E.INVAL);
      const cap=Math.min(copyCount(size),(1<<20)-n);
      if (!cap) { if (size) break; continue; }
      if (ptr>=1n<<32n) { if (n) break; fail(E.FAULT); }
      const have=user.prefix(Number(ptr),cap,'read');
      if (!have && !n) fail(E.FAULT);
      segments.push(user.copyIn(Number(ptr),have)); n+=have;
      if (BigInt(have)<size) break;
    }
    if (!n) return 0n;
    const owned=new Uint8Array(n); let at=0;
    for (const segment of segments) { owned.set(segment,at); at+=segment.length; }
    return BigInt(transfer.write(owned,null));
  }
  if (nr===2 || nr===257) {
    const dir=nr===2?cwd:a,name=text(nr===2?a:b),flags=fdno(nr===2?b:c);
    const access=flags&3,create=!!(flags&0x40),exclusive=!!(flags&0x80),truncate=!!(flags&0x200);
    let fd=p.fds.lowest();if(fd<0)fail(E.MFILE);
    if(!name)fail(E.NOENT);
    if(flags&~(3|0x40|0x80|0x100|0x200|0x400|0x800|0x8000|0x10000|0x20000|0x80000))fail(E.OPNOTSUPP);
    if(access===3||(create&&(flags&0x10000)))fail(E.INVAL);
    const how=(flags&0x20000)||(create&&exclusive)?0:WALK.FOLLOW, entry=look(p,dir,name,how);
    if(typeof entry==='number')return fail(entry);
    const {mnt}=entry;let node=entry.node,made=false;
    if(!node){
      if(!create)fail(E.NOENT);
      if(ending(name).slash)fail(E.ISDIR);
      const parent=making(p,entry), mode=fdno(nr===2?c:d)&~p.fs.umask&0o7777;
      node=owned(p,parent,new File(undefined,mode));parent.entries.set(entry.name,node);made=true;
    } else if(create&&exclusive)fail(E.EXIST);
    if(node instanceof Link)fail(E.LOOP);
    if(!(node instanceof File||node instanceof Dir))fail(E.OPNOTSUPP);
    if((flags&0x10000)&&!node.isDir)fail(E.NOTDIR);
    const writes=!!(access||truncate);
    if(!made){
      if(node.isDir&&writes)fail(E.ISDIR);
      if(writes&&mnt.sb.readonly)fail(E.ROFS);
      if(!may(p.cred,node,(access!==1?MAY.READ:0)|(writes?MAY.WRITE:0)))fail(E.ACCES);
      if(writes)writable(mnt);
    }
    // A newly created inode is already empty. Its initial open is authorized
    // by the parent; its restrictive mode applies to subsequent opens.
    if(!made&&node instanceof File&&truncate){
      // A lazy source can call the owner back. Revalidate both the open
      // identity and the actual descriptor capacity before changing the inode.
      try{node.materialize();}finally{user.check();}
      const fresh=at(p,dir,name,!!how);
      if(fresh.node!==node||fresh.mnt!==mnt)throw new ReadLifetimeError();
      if(!may(p.cred,node,MAY.WRITE))fail(E.ACCES);
      writable(mnt);fd=p.fds.lowest();if(fd<0)fail(E.MFILE);node.truncate(0);
    }
    const kept=flags&~(0x40|0x80|0x200|0x80000);
    return BigInt(p.fds.install(new Description(node.isDir?'dir':'file',{node,mnt,flags:kept,
      path:pathOf(p.fs.root,mnt,node,entry.parent,entry.name),dir:entry.parent,name:entry.name}),{fd,cloexec:!!(flags&0x80000)}));
  }
  if (nr===5) {const x=desc(a);return stat(b,x.node??fail(E.OPNOTSUPP),x.mnt);}
  if (nr===4 || nr===6 || nr===262) {
    const f=nr===262?fdno(d):0,dir=nr===262?a:cwd,name=text(nr===262?b:a);
    if (f & ~(0x100|0x800|0x1000)) fail(E.INVAL);
    if (!name) {
      if (nr!==262 || !(f&0x1000)) fail(E.NOENT);
      const x=fdno(dir)===-100?p.fs.pwd:desc(dir);return stat(c,x.node??fail(E.OPNOTSUPP),x.mnt);
    }
    const x=at(p,dir,name,nr!==6 && !(f&0x100)); return stat(nr===262?c:b,x.node,x.mnt);
  }
  if (nr===89 || nr===267) {
    const name=text(nr===89?a:b), dir=nr===89?cwd:a, ptr=nr===89?b:c, count=fdno(nr===89?c:d);
    if (count<=0) fail(E.INVAL); if (!name) fail(E.NOENT);
    const {node}=at(p,dir,name,false);
    if (!(node instanceof Link)) throw new FsError(E.INVAL);
    const target=node.target; // evaluated by the current VFS link, not synthesized by pathname
    user.check();
    const bytes=new TextEncoder().encode(target).subarray(0,count); copy(ptr,bytes); return BigInt(bytes.length);
  }
  if (nr===21 || nr===269) {
    const dir=nr===21?cwd:a, name=text(nr===21?a:b),mode=fdno(nr===21?b:c);
    if (mode&~7) fail(E.INVAL);if (!name) fail(E.NOENT);
    const {node,mnt}=at(p,dir,name);
    if ((mode&MAY.EXEC) && node.isFile && (mnt.flags&MNT.NOEXEC)) fail(E.ACCES);
    if ((mode&MAY.WRITE) && (mnt.flags&MNT.RDONLY)) fail(E.ROFS);
    // access(2) asks for real IDs, not the effective IDs used by open.
    if (!may(p.cred.with({fsuid:p.cred.uid,fsgid:p.cred.gid}),node,mode)) fail(E.ACCES);
    return 0n;
  }
  throw new RangeError('unsupported path syscall: '+nr);
}
