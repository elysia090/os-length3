import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const HERE = fileURLToPath(new URL(".", import.meta.url));
export const REPO = fileURLToPath(new URL("../..", import.meta.url));
export const BUILD = join(HERE, ".build");
export const TMP = (() => {
    if (!process.argv[1]?.endsWith("/tier1_adversarial.test.mjs")) return null;
    mkdirSync(BUILD, { recursive: true });
    const dir = mkdtempSync(join(BUILD, "test-"));
    process.on("exit", () => rmSync(dir, { force: true, recursive: true }));
    return dir;
})();

export function fixture(name) {
    const path = process.env[name];
    if (!path) throw new Error(`Set ${name} to the corresponding fixture path (see README.md).`);
    return resolve(path);
}
