export function checkStagedWorker(input: {directory:string;argument:string;program:string;sourcePin:string;
  status:number;stdout:Uint8Array;stderr:Uint8Array}):Promise<{mode:string;chromium:string;index:string;compiler:string;
  codec:string;license:string;sdkNotice:string;program:string;ranges:number[][];status:number[];stdoutPerRun:number;stderrPerRun:number}>;
