import {witness} from './witness.mjs';
try {
  const options = await (await fetch('/probe-settings')).json();
  self.postMessage({result: await witness(location.origin + '/', options)});
} catch (error) {
  self.postMessage({error: error.message});
}
