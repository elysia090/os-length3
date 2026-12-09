import {grantProgram} from './grant-program.mjs';
self.onmessage=async({data})=>{try {postMessage({result:await grantProgram(data)})}catch(e){postMessage({error:String(e.stack??e),errno:e.errno})}};
