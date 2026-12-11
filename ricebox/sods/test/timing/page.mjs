// All user-visible line and exit stamps use this page's monotonic clock.
const now = () => performance.now();
const nonce = () => Array.from(crypto.getRandomValues(new Uint8Array(12)),
  byte => byte.toString(16).padStart(2, "0")).join("");
const post = (path, data) => fetch(path, {method: "POST", body: JSON.stringify(data)})
  .then(response => { if (!response.ok) throw Error(path + ": " + response.status); });
const inputs = JSON.parse(document.querySelector("#inputs").textContent);
let firstLineReport;

function guest(worker, cold, start, key) {
  return new Promise((resolve, reject) => {
    let pageLine;
    worker.onerror = event => reject(Error(event.message));
    worker.onmessage = ({data}) => {
      if (data.error) return reject(Error(data.error));
      if (data.nonce !== key) return reject(Error("wrong guest nonce"));
      if (data.kind === "line" && pageLine === undefined) {
        pageLine = now();
        // Do not wait on instrumentation before starting the next guest.
        if (cold) firstLineReport = post("/line", {nonce: key});
      } else if (data.kind === "exit" && pageLine !== undefined) {
        resolve({...data, start, pageLine, pageExit: now()});
      } else reject(Error("missing, duplicate or out-of-order guest event"));
    };
    worker.postMessage({...inputs, cold, nonce: key});
  });
}

let worker;
try {
  const coldNonce = nonce(), warmNonce = nonce(), start = now();
  worker = new Worker("/worker.mjs", {type: "module"});
  const cold = await guest(worker, true, start, coldNonce);
  const warm = await guest(worker, false, now(), warmNonce);
  await firstLineReport;
  await post("/done", {cold, warm, pageOrigin: performance.timeOrigin, browser: navigator.userAgent});
} catch (error) {
  await post("/done", {error: String(error)});
} finally {
  worker?.terminate();
}
