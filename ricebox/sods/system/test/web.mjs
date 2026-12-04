const worker = new Worker(new URL('./worker.mjs', import.meta.url), {type: 'module'});
self.witnessLines = [];
worker.onmessage = ({data}) => {
  if (typeof data.line === 'string') { self.witnessLines.push(data.line); return; }
  self.witnessResult = data;
  worker.terminate();
};
worker.onerror = ({message}) => { self.witnessResult = {error: message}; };
