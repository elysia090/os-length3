import {lifetimeProgram} from './lifetime-program.mjs';
import {grantProgram} from './grant-program.mjs';
self.onmessage=async({data})=>{try {postMessage({result:await (data.scenario?lifetimeProgram:grantProgram)(data)})}catch(e){postMessage({error:String(e.stack??e),errno:e.errno})}};
