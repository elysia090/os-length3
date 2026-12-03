import assert from 'node:assert/strict';
import {test} from 'node:test';
import {TerminalControls} from './controls.ts';

const E = '\x1b', B = '\x07', A = E + ']', T = E + '\\';
const b64 = (s: string) => Buffer.from(s).toString('base64');
function read(chunks: string[], allowClipboard = true) {
  const stream = new TerminalControls(), events: (string | number | null)[] = [];
  const sink = {status: (n: number | null) => events.push(n),
    ...(allowClipboard ? {clipboard: (s: string) => events.push(s)} : {})};
  return {text: chunks.map(chunk => stream.feed(chunk, sink)).join(''), events};
}

test('both OSC delimiters and ordinary VT commands survive every single transport split', () => {
  const bytes = `before\r\n${E}[31mred${E}[0m${A}133;D;17${T}${A}52;c;${b64('日本語\n')}${B}${A}133;D${B}${A}0;hidden${T}after`;
  const expected = {text: `before\r\n${E}[31mred${E}[0mafter`, events: [17, '日本語\n', null]};
  assert.deepEqual(read([bytes]), expected);
  for (let i = 0; i <= bytes.length; i++) assert.deepEqual(read([bytes.slice(0,i), '', bytes.slice(i)]), expected);
  assert.deepEqual(read(bytes.split('')), expected);
});
test('all partitions of a short OSC agree; no partial status or payload escapes', () => {
  const bytes = A + '133;D;7' + T + 'x';
  for (let mask = 0; mask < 1 << (bytes.length - 1); mask++) {
    const chunks = []; let start = 0;
    for (let i = 1; i < bytes.length; i++) if (mask & (1 << (i - 1))) { chunks.push(bytes.slice(start,i)); start=i; }
    chunks.push(bytes.slice(start)); assert.deepEqual(read(chunks), {text: 'x', events: [7]});
  }
});
test('clipboard is capability-gated, fatal UTF-8, strict alphabet, no query/embedded newline; status is exact', () => {
  const seq = (body: string) => A + body + B;
  assert.deepEqual(read(['before', seq('52;c;'+b64('data')), 'after'],false), {text:'beforeafter', events:[]});
  const inputs=['52;c;?', '52;c;/w==','52;%;;','52;c;YQ==\n','133;D;1\n','133;D;', '133;D;01x'];
  assert.deepEqual(read(inputs.map(seq)), {text:'',events:[]});
  assert.deepEqual(read([seq('52;;'),seq('133;D;01')]),{text:'',events:['',1]});
});
test('malformed and oversized OSC stop at a delimiter, not in visible text; an incomplete tail emits no effects', () => {
  assert.deepEqual(read([A+'52;c;'+b64('never'), E, '[', '32mgreen']), {text:E+'[32mgreen',events:[]});
  assert.deepEqual(read([A+'133;D;3'+E, ']133;D;2'+B]), {text:'',events:[2]});
  assert.deepEqual(read([A+'133;D;5'+E]),{text:'',events:[]});
  const body = 'x'.repeat(1024);
  assert.deepEqual(read([A+'52;c;', ...Array<string>(8193).fill(body), B, 'ok']), {text:'ok',events:[]});
});
test('plain, unknown, denied, and slowly fragmented large frames', () => {
  const body = 'A'.repeat(1 << 16);
  assert.deepEqual(read(['plain\n']), {text:'plain\n',events:[]});
  const chunks = [A, '0;', ...body.split(''), T, 'done'];
  assert.deepEqual(read(chunks), {text:'done',events:[]});
  chunks[1]='52;c;';
  assert.deepEqual(read(chunks,false), {text:'done',events:[]});
});

test('visible output, completion and custom prompt boundaries arrive in wire order at every split', () => {
  const wire='partial'+A+'133;D;7'+T+A+'133;A'+B+'custom> '+A+'133;B'+T;
  for(let offset=0;offset<=wire.length;offset++) {
    const stream=new TerminalControls(), events:(string|number)[]=[];
    let text='';
    const flush=()=>{if(text){events.push(text);text='';}};
    const sink={text:(s:string)=>{text+=s;},status:(n:number|null)=>{flush();events.push(n??-1);},
      prompt:(edge:'start'|'end')=>{flush();events.push(edge);}};
    assert.equal(stream.feed(wire.slice(0,offset),sink),'');
    assert.equal(stream.feed(wire.slice(offset),sink),''); flush();
    assert.deepEqual(events,['partial',7,'start','custom> ','end']);
  }
});
