import {readFile, readdir} from 'node:fs/promises';
import {snapshot} from './snapshot.mjs';
import {startMachine} from '../../src/index.mjs';
import assert from 'node:assert/strict';

const [compiler, kernel, manifest, name = 'shell', mib = 32] = process.argv.slice(2);
const files = (await readdir(manifest)).sort();
const rootfs = await Promise.all(files.map(name => readFile(manifest + '/' + name)));
const [wasm, image] = await Promise.all([readFile(compiler), readFile(kernel)]);
if (name === 'snapshot') {
  const report = await snapshot(wasm, image, rootfs, Number(process.env.RUNS || 6));
  console.log(JSON.stringify(report, (_, v) => typeof v === 'bigint' ? Number(v) : v));
} else {
  await checkRequest();
}

async function checkRequest() {
  const python = `
import mmap,os,socket,threading,time
print(sum(range(1000000)),flush=True)
a,b=socket.socketpair()
t=threading.Thread(target=a.send,args=(b'unix',))
t.start()
assert b.recv(4) == b'unix'
t.join()
with open('/usr/bin/bash','rb') as f:
    m=mmap.mmap(f.fileno(),4096,access=mmap.ACCESS_COPY)
    assert m[0]==127
    m[0]=10
    pid=os.fork()
    if not pid:
        m[0]=29
        os._exit(0 if m[0]==29 else 1)
    assert os.waitpid(pid,0)[1]==0 and m[0]==10 and f.read(1)==b'\\x7f'
time.sleep(.01)
print('ok')
`;
  const network = `
import http.server,socket,threading,urllib.request
class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body=self.path.encode()*1000
        self.send_response(200); self.send_header('Content-Length',str(len(body))); self.end_headers(); self.wfile.write(body)
    def log_message(self,*a): pass
server=http.server.HTTPServer(('127.0.0.1',0),Page)
threading.Thread(target=server.serve_forever,daemon=True).start()
print(len(urllib.request.urlopen('http://127.0.0.1:%d/ping'%server.server_port).read()))
a,b=[socket.socket(socket.AF_INET,socket.SOCK_DGRAM) for _ in range(2)]
a.bind(('127.0.0.1',0)); b.sendto(b'datagram',a.getsockname()); print(a.recv(99).decode())
try: socket.create_connection(('192.0.2.1',80),1)
except OSError as e: print(e.strerror)
`;
  const workloads = {
    shell: [['bash', '-c', 'cat | tr a-z A-Z; echo err >&2; exit 7'], 'alpha', 'ALPHA', 7, 'err\n'],
    python: [['python3', '-c', python], '', '499999500000\nok\n', 0, ''],
    network: [['python3', '-c', network], '', '5000\ndatagram\nNetwork is unreachable\n', 0, ''],
    exec: [['bash', '-c', 'for ((i=0;i<100;i++));do /usr/bin/true || exit;done;echo ok'], '', 'ok\n', 0, ''],
    awk: [['awk', '{print $1}'], 'hi there', 'hi\n', 0, ''],
    tools: [['sh', '-ec', 'id -u; uname -s; ls /etc/os-release; printf abc | sed s/a/z/ | grep z; sleep 0.01'], '', '1000\nLinux\n/etc/os-release\nzbc\n', 0, ''],
    cli: [['bash','-c', 'set -e; id -u; head -1 /etc/os-release; echo abc | sed s/a/z/ | grep z; echo 42 | jq .;echo read > /tmp/t; cat /tmp/t;test ! -w /usr/bin/bash'], '', '1000\nPRETTY_NAME="Debian GNU/Linux 13 (trixie)"\nzbc\n42\nread\n', 0, ''],
    mapping: [['bash', '-ec', 'cd /tmp; cat > check.c; gcc check.c -o check; ./check'],
      name === 'mapping' ? await readFile(new URL('./mapping.c', import.meta.url), 'utf8') : '', 'mappings ok\n', 0, ''],
    gcc: [['bash', '-c', 'cd /tmp; cat > main.c; gcc main.c -o main && ./main'], '#include <stdio.h>\nint main(){puts("gcc ok");return 7;}\n', 'gcc ok\n', 7, ''],
  };
  const [argv, data, output, status, err] = workloads[name];
  const start = performance.now();
  const cpu = await startMachine(wasm, {
    image, rootfs, ramBytes: Number(mib) * 1048576, bootUnits: 200_000_000n,
  });
  const boot = cpu.work();
  console.log('boot', performance.now() - start, boot.units);
  try {
    for (let i = 0; i < Number(process.env.RUNS || 3); ++i) {
      const input = name === 'shell' ? ['alpha', 'beta', 'gamma'][i%3] : data;
      const t = performance.now(), before = cpu.resources();
      const r = await cpu.runBatch(argv, Buffer.from(input), 2_000_000_000n);
      console.log(name, {ms: performance.now()-t, restoredPages: r.restoredPages,
        units: cpu.work().units-boot.units, decoded: cpu.work().decoded-boot.decoded,
        compilations: cpu.resources().compilations-before.compilations});
      const result = [r.exit, Buffer.from(r.stdout).toString(), Buffer.from(r.stderr).toString()];
      console.log('result', result);
      assert.deepEqual(result, [status, name === 'shell' ? input.toUpperCase() : output, err]);
      assert.equal(r.restoredPages === 0, i === 0);
    }
  } catch (error) {
    console.error('pc', cpu.context().pc.toString(16), Buffer.from(cpu.instructionBytes()).toString('hex'));
    throw error;
  } finally {
    cpu.discard();
  }
}
