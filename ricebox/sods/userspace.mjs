import { memoryAt, syscallStop } from "./src/user-stop.mjs";
import { Image } from "./src/image.mjs";
import { open } from "./src/index.mjs";
import { captureInputs, enter } from "./src/launch.mjs";

/** External syscall ownership is chosen before translation, never after a trap. */
export function openUserspace(translatorBytes) { return open(translatorBytes, {profile: "userspace"}); }

export async function startUserspace(image, options) {
  if (!(image instanceof Image) || image.profile !== "userspace")
    throw new TypeError("expected an external userspace image");
  const inputs = captureInputs(options);
  const api = new WebAssembly.Instance(await image.module()).exports;
  const link = image.connect(api);
  function stop(status) {
    if (status === -2) {
      let live = true;
      return Object.freeze({kind: "need-code", pc: BigInt.asUintN(64, api.requestedPC.value), async resume() {
        if (!live) throw new Error("process stop already consumed");
        live = false;
        return stop(await link());
      }});
    }
    if (status !== -3) throw new Error("unexpected external process status " + status);
    return syscallStop(api, guard => memoryAt(api, guard), value => stop(api.sysret(value)));
  }
  return stop(enter(api, inputs));
}

// An explicitly granted external address space, not a standalone fallback.
export {openMapped} from "./src/mapped.mjs";
