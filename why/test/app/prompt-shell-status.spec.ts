// Commands below are fixed fixture strings. The real shell and browser exchange bytes under test control,
// without an HTTP shell endpoint, access to a user repository or a Remote. stdout and stderr use one pipe.
import {expect, test, type Page} from '@playwright/test';
import {spawn, spawnSync} from 'node:child_process';
import {mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {StringDecoder} from 'node:string_decoder';
import {asOne} from '../../app/pages/bench/prompt-line.ts';
import {openPromptFixture, promptFixtureServer} from './support/prompt-session.ts';

let fx:Awaited<ReturnType<typeof promptFixtureServer>>;
test.beforeAll(async()=>{fx=await promptFixtureServer();});
test.afterAll(async()=>{await fx?.server.close();});
const shells=[
  {name:'Bash',program:'bash',available:spawnSync('bash',['--version']).status===0},
  {name:'BusyBox ash',program:process.env.WHY_TEST_BUSYBOX||'busybox',
    available:spawnSync(process.env.WHY_TEST_BUSYBOX||'busybox',['ash','-c',':']).status===0},
] as const;
const first="printf 'looks $ '; IFS= read -r answer; printf '\\nread:%s\\n' \"$answer\"; (exit 7)";
const second="value='two'\nprintf 'second:%s' \"$value\"";
type Answer = {output:string;status:number|null};
declare global {interface Window {shellAnswers: (Answer|undefined)[]}}

async function launch(page:Page,kind:'framed'|'legacy'|'bare',selected:typeof shells[number]) {
  await openPromptFixture(page,fx.origin,true);
  await page.evaluate(()=>{window.shellAnswers=[];window.ownerFixture.start('left');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.term.sessionFor('fixture').running)).toBe(true);
  const dir=await mkdtemp(join(tmpdir(),'why-shell-status-'));
  const profile=join(dir,'custom.sh'),rc=join(dir,'rc'), home=join(dir,'home');
  const prompt=kind==='bare'?'bare $ ':kind==='legacy'?'legacy> ':'custom> ';
  await writeFile(profile,"PS1='custom> '\n");
  // Only the profile directory is redirected to the fixture: the real distribution brackets its final PS1.
  const shrc=await readFile(fileURLToPath(new URL('../../../ricebox/distribution/etc/length3/shrc',import.meta.url)),'utf8');
  await writeFile(rc,kind==='framed'?shrc.replace('/etc/profile.d/*.sh',profile):
    kind==='legacy'?"PS1=$'\\033]133;D;''$?'$'\\a''legacy> '\n":"PS1='bare $ '\n");
  const args=selected.name==='Bash'?['--noprofile','--noediting','--rcfile',rc,'-i']:['ash','-i'];
  const cmd=spawn('/bin/sh',['-c','exec "$@" 2>&1','fixture',selected.program,...args],
    {cwd:dir,env:{PATH:process.env.PATH,HOME:home,ENV:rc,TERM:'dumb',LC_ALL:'C',XDG_DATA_HOME:dir,XDG_STATE_HOME:dir},stdio:['pipe','pipe','pipe']});
  const decoder=new StringDecoder('utf8'); let chain=Promise.resolve(), closed=false;
  const raw:string[]=[]; let release=()=>{}, splitD=false;
  const deliver=(text:string)=>page.evaluate(text=>window.ownerFixture.guests[0].postMessage({type:'fixtureOutput',text}),text);
  const status='\x1b]133;D;7\x07', promptEnd='\x1b]133;B\x07';
  let wanted=kind==='bare'?'':status, carry='';
  const split=async(s:string)=>{
    if(!s||closed)return;
    // Also split ordinary real shell writes inside an OSC prefix, not only at the gate below.
    const at=s.indexOf('\x1b]133;')+3;
    if(at>2){await deliver(s.slice(0,at));await deliver(s.slice(at));}
    else await deliver(s);
  };
  async function receive(chunk:string):Promise<void>{
    if(closed)return;
    const s=carry+chunk;carry='';
    if(!wanted)return split(s);
    const i=s.indexOf(wanted);
    if(i<0){
      // An OS pipe read need not contain the whole status mark. Keep only its possible prefix.
      let n=Math.min(s.length,wanted.length-1);
      while(n&&!s.endsWith(wanted.slice(0,n)))n--;
      carry=s.slice(s.length-n);
      return split(s.slice(0,s.length-n));
    }
    const token=wanted;
    await split(s.slice(0,i));
    if(token===status){
      await split(token);
      if(kind==='framed'){wanted=promptEnd;return receive(s.slice(i+token.length));}
    }
    wanted='';
    // Legacy D completes the run, but no prompt text is present yet; on the framed path the
    // custom text is present but no B has arrived. Neither may dispatch the queued command.
    const gate=new Promise<void>(r=>{release=r;});splitD=true;
    await gate;
    if(token===promptEnd)await split(token);
    await split(s.slice(i+token.length));
  }
  cmd.stdout.on('data',(b:Buffer)=>{
    const s=decoder.write(b);raw.push(s);
    chain=chain.then(()=>receive(s)).catch(e=>{if(!closed)throw e;});
  });
  async function stop(){closed=true; release(); cmd.stdin.end(); if(cmd.exitCode===null)cmd.kill('SIGTERM');
    if(cmd.exitCode===null) await Promise.race([new Promise<void>(r=>cmd.once('close',()=>r())),new Promise<void>(r=>setTimeout(r,500))]);
    if(cmd.exitCode===null&&cmd.signalCode===null)cmd.kill('SIGKILL');
    await chain;await rm(dir,{recursive:true,force:true});}
  return {prompt,cmd,raw,split:()=>splitD,release:()=>release(),stop};
}

for(const selected of shells) for(const kind of ['framed','legacy','bare'] as const) test(selected.name+': '+kind+' prompt distinguishes command, input, status and next run',async({page})=>{
  test.skip(!selected.available,selected.name+' unavailable');
  const shell=await launch(page,kind,selected);
  try {
    await expect.poll(()=>page.evaluate(()=>window.ownerFixture.term.sessionFor('fixture').promptLine)).toBe(shell.prompt);
    await page.evaluate(({first,second})=>{
      const s=window.ownerFixture.term.sessionFor('fixture');
      void s.run(first).then(r=>window.shellAnswers[0]=r); void s.run(second).then(r=>window.shellAnswers[1]=r);
    },{first,second});
    const inputs=()=>page.evaluate(()=>window.ownerFixture.inputs[0]);
    await expect.poll(inputs).toEqual([first+'\n']);
    shell.cmd.stdin.write(first+'\n');
    await expect.poll(()=>page.evaluate(()=>window.ownerFixture.term.sessionFor('fixture').runs[0]?.output.includes('looks $ '))).toBe(true);
    expect(await page.evaluate(()=>window.shellAnswers.length)).toBe(0);
    expect(await inputs()).toEqual([first+'\n']);
    await page.evaluate(()=>{
      const s=window.ownerFixture.term.sessionFor('fixture');
      s.shown('from an independent Agent','elsewhere',0);
    });
    expect(await page.evaluate(()=>window.ownerFixture.owner.promptHolds('fixture','left'))).toBe('busy');
    await page.evaluate(()=>window.ownerFixture.term.sessionFor('fixture').send('answer'));
    await expect.poll(inputs).toEqual([first+'\n','answer\n']); shell.cmd.stdin.write('answer\n');
    if(kind==='bare'){
      await expect.poll(()=>shell.raw.join('').endsWith(shell.prompt)).toBe(true);
      await expect.poll(()=>page.evaluate(()=>window.ownerFixture.term.sessionFor('fixture').runs[0]?.output.includes('read:answer'))).toBe(true);
      expect(await page.evaluate(()=>window.shellAnswers.length)).toBe(0);
      await page.evaluate(()=>window.ownerFixture.owner.stopPrompt('fixture',true));
      await expect.poll(()=>page.evaluate(()=>window.shellAnswers.map(r=>r?.status))).toEqual([null,null]);
      expect(await inputs()).toEqual([first+'\n','answer\n']);
      return;
    }
    await expect.poll(()=>page.evaluate(()=>window.shellAnswers[0]?.status)).toBe(7);
    await expect.poll(shell.split).toBe(true);
    expect(await inputs()).toEqual([first+'\n','answer\n']);
    shell.release();
    await expect.poll(inputs).toEqual([first+'\n','answer\n',asOne(second+'\n')]);
    shell.cmd.stdin.write(asOne(second+'\n'));
    await expect.poll(()=>page.evaluate(()=>window.shellAnswers[1]?.status)).toBe(0);
    const answers=await page.evaluate(()=>window.shellAnswers);
    expect(answers[0]?.output).toContain('read:answer');expect(answers[0]?.output).not.toContain(shell.prompt);
    expect(answers[1]?.output).toMatch(/second:two$/);
    expect(await page.evaluate(()=>window.ownerFixture.term.sessionFor('fixture').runs.map(r=>r.line))).toEqual([first,'from an independent Agent',second]);
  } finally {await shell.stop();}
});
