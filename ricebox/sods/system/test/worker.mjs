import {witness} from './witness.mjs';
try {
  self.postMessage({result: await witness(location.origin + '/')});
} catch (error) {
  self.postMessage({error: error.message});
}
