let sent = Promise.resolve();
const emit = event => sent = sent.then(async () => {
  const response = await fetch('/receipt', {method: 'POST', body: JSON.stringify(event)});
  if (!response.ok) throw new Error('Test event receiver');
});
try {
  const settings = await (await fetch('/settings')).json();
  const name = 'sods-' + crypto.randomUUID();
  const results = [];
  for (const phase of ['write', 'read']) {
    const worker = new Worker(new URL('./worker.mjs', import.meta.url), {type: 'module'});
    try {
      results.push(await new Promise((ok, fail) => {
        worker.onmessage = ({data}) => {
          if (data.line) void emit({line: phase + ': ' + data.line});
          if (data.result) ok(data.result);
          if (data.error) fail(new Error(data.error));
        };
        worker.onerror = error => fail(new Error(error.message));
        worker.postMessage({phase, name, pin: settings[phase], seedPin: settings.seed});
      }));
    } finally {
      worker.terminate();
    }
  }
  await emit({result: {results}});
} catch (error) {
  await emit({result: {error: String(error.stack ?? error)}});
}
