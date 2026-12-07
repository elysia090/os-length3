// Internal staging entry used by the package and browser verification suites.
// Not a public executable. The installed standalone command is ricebox.
import {lstatSync, readFileSync, realpathSync} from 'node:fs';
import {dirname, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {parseArgs} from 'node:util';
import {authoredPlan} from './plan.ts';
import {stagePlan} from './stage.ts';

const usage = `Usage:
  node author.js [DECLARATION_JSON [NEW_SITE]]
  node author.js --preview [DECLARATION_JSON]

The starter uses the bundled Ricebox guest and writes ./ricebox-site. Add a
local ./ricebox.json to change terminal settings or choose another guest.
Preview serves a temporary site on loopback and removes it when stopped.

To use your own prepared guest in ./prepared:
{
  "guest": {
    "webrootSha256": "<trusted SHA-256 of webroot.json>",
    "mukSha256": "<trusted SHA-256 of muk.json>"
  }
}

The prepared directory defaults to ./prepared next to ricebox.json. The
terminal starts /bin/sh -i with an 80 by 24 grid. Set guest.directory or
terminal.argv, terminal.cols, terminal.rows, and terminal.autoStart to override.`;

function readDeclaration(source: string, defaultGuest?: Parameters<typeof authoredPlan>[1]) {
  try {
    const plan = authoredPlan(JSON.parse(readFileSync(source, 'utf8')), defaultGuest);
    plan.guest = {...plan.guest, directory: resolve(dirname(source), plan.guest.directory)};
    return plan;
  }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') throw new Error(`${source}: declaration not found. See --help for an example.`);
    throw new Error(`${source}: ${error instanceof Error ? error.message : String(error)}`);
  }
}

function starterPlan(config?: string) {
  const local = resolve(config ?? 'ricebox.json');
  const bundled = fileURLToPath(new URL('default/ricebox.json', import.meta.url));
  const supplied = lstatSync(bundled, {throwIfNoEntry: false}) && readDeclaration(bundled);
  const plan = !config && supplied && !lstatSync(local, {throwIfNoEntry: false})
    ? supplied : readDeclaration(local, supplied?.guest);
  return {...plan, bundled: plan.guest.directory === supplied?.guest.directory};
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) try {
  const {values, positionals} = parseArgs({allowPositionals: true, options: {
    help: {type: 'boolean', short: 'h'}, preview: {type: 'boolean'},
  }});
  if (values.help) console.log(usage);
  else {
    const [config, destination, ...extra] = positionals;
    if (extra.length || (values.preview && destination !== undefined)) throw new Error(usage);
    if (!values.preview) await stagePlan(starterPlan(config), destination ?? 'ricebox-site');
    else {
      const controller = new AbortController(), stop = () => controller.abort();
      process.once('SIGINT', stop);
      process.once('SIGTERM', stop);
      try { await stagePlan(starterPlan(config), controller.signal); }
      finally { process.off('SIGINT', stop); process.off('SIGTERM', stop); }
    }
  }
} catch (error) {
  console.error(`Ricebox staging: ${error instanceof Error ? error.message : String(error)}`);
  process.exitCode = 1;
}
