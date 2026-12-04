import {witness} from './witness.mjs';
try {
  const options = await (await fetch('/probe-settings')).json();
  const report = options.userspace ? line => self.postMessage({line}) : undefined;
  self.postMessage({result: await witness(location.origin + '/', options, report)});
} catch (error) {
  self.postMessage({error: error.message});
}
