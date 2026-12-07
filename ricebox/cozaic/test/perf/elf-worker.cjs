'use strict';
// Drive the unchanged Cozaic Worker from test/browser; do not mock its object copy.
const fs = require('node:fs'), path = require('node:path'), http = require('node:http');
const {chromium} = require(process.env.PLAYWRIGHT || 'playwright');
const [dir, schedule, output] = process.argv.slice(2);
const plan = JSON.parse(fs.readFileSync(schedule)), cold = plan.stage === 'cold';
const worker = fs.readFileSync(path.join(__dirname, '../browser/raw-compiler-worker.js'));

async function main() {
  const browser = await chromium.launch({executablePath:process.env.CHROME, args:['--disable-dev-shm-usage']});
  const ctx = await browser.newContext({serviceWorkers:'block'}), servers = [], pages = {};
  const file = fs.openSync(output, 'w');
  try {
    for (const v of plan.variants) {
      const routes = {
        '/': ['text/html', '<!doctype html><title>Cozaic section table</title>'],
        '/cozaic.wasm': ['application/wasm', fs.readFileSync(path.join(dir, v, 'bin/cozaic.wasm'))],
        '/worker.js': ['text/javascript', worker],
      };
      const server = http.createServer((req, res) => {
        const route = routes[req.url];
        if (!route) { res.writeHead(404); return res.end(); }
        res.writeHead(200, {'Content-Type':route[0], 'Cross-Origin-Opener-Policy':'same-origin',
          'Cross-Origin-Embedder-Policy':'require-corp', 'Cache-Control':'no-store'});
        res.end(route[1]);
      });
      await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
      servers.push(server);
      const page = await ctx.newPage();
      pages[v] = page;
      await page.goto('http://127.0.0.1:' + server.address().port);
      const inputs = {}, expected = {};
      for (const name of plan.names) {
        inputs[name] = [...fs.readFileSync(plan.paths[name])];
        expected[name] = [...fs.readFileSync(path.join(dir, 'base/bin', name + '.expected.o'))];
      }
      await page.evaluate(({cold, inputs, expected}) => {
        const persistent = cold ? null : new Worker('/worker.js', {type:'module'});
        for (const name of Object.keys(inputs)) {
          inputs[name] = Uint8Array.from(inputs[name]);
          expected[name] = Uint8Array.from(expected[name]);
        }
        globalThis.sample = ({name, iters}) => new Promise((resolve, reject) => {
          const request = {kind:cold?'compile':'bench', groups:1, iters, source:inputs[name].slice().buffer};
          const start = performance.now(), w = persistent || new Worker('/worker.js', {type:'module'});
          const timer = setTimeout(() => { w.terminate(); reject(Error('Worker timeout')); }, 30000);
          w.onerror = event => { clearTimeout(timer); reject(Error(event.message)); };
          w.onmessage = ({data}) => {
            const end = performance.now();
            clearTimeout(timer);
            if (cold) w.terminate();
            const want = expected[name], got = data.bytes;
            if (data.kind !== (cold?'artifact':'bench') || !got ||
                got.length !== want.length || got.some((x, i) => x !== want[i])) {
              return reject(Error('Object mismatch: ' + name));
            }
            resolve(cold ? (end-start)*1000 : data.samples[0]);
          };
          w.postMessage(request, [request.source]);
        });
      }, {cold, inputs, expected});
    }
    const run = (v, name, iters) => pages[v].evaluate(args => sample(args), {name, iters});
    for (const v of plan.variants)
      for (const name of plan.names) await run(v, name, cold ? 1 : plan.warm[name]);
    for (const e of plan.events) {
      const us = await run(e.variant, e.case, e.iters);
      fs.writeSync(file, JSON.stringify({...e, us})+'\n');
    }
    console.log(JSON.stringify({stage:plan.stage, version:browser.version(), requests:plan.events.length}));
  } finally {
    fs.closeSync(file);
    await browser.close();
    for (const server of servers) server.close();
  }
}
main().catch(err => { console.error(err); process.exitCode=1; });
