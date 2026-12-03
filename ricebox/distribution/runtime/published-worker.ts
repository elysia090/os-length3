import {serveGuest} from './guest-worker.ts';
import {loadPublishedActivation} from './published-activation.ts';

serveGuest(loadPublishedActivation);
