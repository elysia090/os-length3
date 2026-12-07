'use strict';
const fs=require('node:fs'),http=require('node:http'),p=require('node:path');
const {spawn}=require('node:child_process');
const readline=require('node:readline');
const {chromium}=require(process.env.PLAYWRIGHT||'playwright');
const [directory, suite='macros']=process.argv.slice(2);
if(!directory||!['macros','lines'].includes(suite))
 throw Error('usage: node preprocessing-benchmark.cjs BENCHMARK_DIRECTORY [macros|lines]');
const bench=p.resolve(directory), variants=['baseline','candidate'];
const cases=[['small',0,2000],['small',1,2000],['stack',0,600],['stack',1,600],['word',1,350],['features',1,700],
 ['errno_numbers',1,350],['expansion',1,350],['undef',1,50],['collision_prefix',0,30]];
const lineCases=[['small',0,1500],['stack',1,250],['word',1,150],
 ['line_256',1,50],['line_512',1,30],['line_1024',1,15],['line_mapped',1,15]];

const routes={
 '/':['text/html','<!doctype html><title>Cozaic preprocessing benchmark</title>'],
 '/worker.js':['text/javascript',fs.readFileSync(p.join(__dirname,'preprocessing-benchmark-worker.js'))],
};
for(const variant of variants)
 routes['/'+variant+'.wasm']=['application/wasm',fs.readFileSync(p.join(bench,variant,'cozaic.wasm'))];
const server=http.createServer((req,res)=>{
 const v=routes[req.url];
 res.writeHead(v?200:404,{'Content-Type':v?.[0]||'text/plain',
  'Cross-Origin-Opener-Policy':'same-origin','Cross-Origin-Embedder-Policy':'require-corp'});
 res.end(v?.[1]||'');
});
const relative=(name)=>p.join(bench,'corpus',name+'.c');
async function native(){
 const procs=Object.fromEntries(variants.map(v=>[v,spawn(p.join(bench,v,'resident'),[],
  {stdio:['pipe','pipe','inherit']})]));
 const lines=Object.fromEntries(variants.map(v=>[v,readline.createInterface({input:procs[v].stdout})[Symbol.asyncIterator]()]));
 return {setup:async()=>{}, run:async(v,k,mode,count)=>{
   procs[v].stdin.write([mode,count,relative(k)].join(' ')+'\n');
   const line=(await lines[v].next()).value;
   if(!line)throw Error(v+' '+k+' native benchmark failed');
   const [us,size,digest]=line.split(' ').map(Number);
   return {us,size,digest};
 },stop:async()=>{for(const proc of Object.values(procs))proc.stdin.end();}};
}
async function worker(browser){
 const page=await browser.newPage();
 await page.goto('http://127.0.0.1:'+server.address().port+'/');
 await page.evaluate(async variants=>{
   const ws=Object.fromEntries(variants.map(v=>[v,new Worker('/worker.js')]));
   globalThis.sample=(v,msg)=>new Promise((resolve,reject)=>{
     ws[v].onmessage=({data})=>data.error?reject(Error(data.error)):resolve(data);
     ws[v].onerror=e=>reject(Error(e.message));
     ws[v].postMessage(msg);
   });
   for(const v of variants)await sample(v,{wasm:'/'+v+'.wasm'});
 },variants);
 return {setup:async k=>{
   const source=[...fs.readFileSync(relative(k))];
   await page.evaluate(async({variants,source})=>{
     for(const v of variants)await sample(v,{source});
   },{variants,source});
 },run:(v,k,mode,count)=>page.evaluate(({v,mode,count})=>sample(v,{mode,count}),{v,mode,count}),
 stop:()=>page.close()};
}
const median=xs=>xs.slice().sort((a,b)=>a-b)[xs.length>>1];
async function measure(host,api,known){
 const receipt={};
 for(const [k,mode,count] of (suite==='lines'?lineCases:cases)){
   const name=k+'/'+mode;
   await api.setup(k);
   const warm=host==='native'?2:4;
   for(let i=0;i<warm;i++)for(const v of variants)await api.run(v,k,mode,count);
   const times=Object.fromEntries(variants.map(v=>[v,[]])), fractions=[];
   for(let i=0;i<16;i++){
     const order=i%2?[1,0,0,1]:[0,1,1,0], pair=[0,0];
     for(const index of order){
       const v=variants[index],r=await api.run(v,k,mode,count);
       const signature=r.size+'/'+r.digest;
       if(known[name]&&known[name]!==signature)throw Error('inconsistent data '+name);
       known[name]=signature;
       times[v].push(r.us);
       pair[index]+=r.us/2;
     }
     fractions.push(pair[1]/pair[0]);
   }
   receipt[name]={baseline:median(times[variants[0]]),candidate:median(times[variants[1]]),
    ratio:median(fractions),wins:fractions.filter(x=>x<1).length,output:known[name]};
   console.log(host,name,JSON.stringify(receipt[name]));
 }
 return receipt;
}
(async()=>{
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 const exact={}, result={};
 const n=await native();
 try{result.native=await measure('native',n,exact);}finally{await n.stop();}
 const browser=await chromium.launch({executablePath:process.env.CHROME,args:['--no-sandbox','--disable-dev-shm-usage']});
 try{
   result.chromeVersion=browser.version();
   const w=await worker(browser);
   try{result.chrome=await measure('chrome',w,exact);}finally{await w.stop();}
 }finally{await browser.close();server.close();}
 fs.writeFileSync(p.join(bench,suite+'-timings.json'),JSON.stringify(result,null,2)+'\n');
})().catch(err=>{console.error(err);server.close();process.exitCode=1;});
