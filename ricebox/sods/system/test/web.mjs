const worker = new Worker(new URL('./worker.mjs', import.meta.url), {type: 'module'});
worker.onmessage = ({data}) => {
  self.witnessResult = data;
  worker.terminate();
};
worker.onerror = ({message}) => { self.witnessResult = {error: message}; };
