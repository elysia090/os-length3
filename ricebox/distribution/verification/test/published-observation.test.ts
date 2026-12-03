import assert from 'node:assert/strict';
import {test} from 'node:test';
import {formatPublishedReport, observePublished} from '../published-observation.ts';

const digest = (n: number) => n.toString(16).padStart(64, '0');
const wasm = () => new WebAssembly.Module(Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0));

test('only the exact module present in this runner counts as admitted', () => {
  const trace = observePublished(digest(1)), other = observePublished(digest(1));
  const maker = wasm(), ready = wasm();
  trace.select('maker', 'maker', digest(2));
  trace.verified('maker', maker);
  trace.select('ready', 'program', digest(3));
  trace.select('ready', 'program', digest(3)); // waiting poll does not make another record
  trace.verified('ready', ready);
  trace.select('pending', 'program', digest(4));
  other.select('ready', 'program', digest(3));

  const observed = trace.report('wait-status', [maker, wasm()], 2);
  assert.deepEqual(observed.recent.map(x => x.phase), ['admitted', 'verified', 'selected']);
  assert.deepEqual(other.report('wait-status', [ready], 1).recent.map(x => x.phase), ['selected']);
  assert.equal(trace.report('wait-status', [maker, ready], 2).recent[1].phase, 'admitted');

  trace.select('ready', 'program', digest(3)); // a later demand is not the previous delivery
  assert.equal(trace.report('wait-status', [ready], 1).recent.at(-1)?.phase, 'selected');
});

test('the observation and output are bounded, with no arbitrary child text', () => {
  const trace = observePublished(digest(1)), target = wasm();
  for (let i = 10; i < 20; i++) trace.select('program-' + i, 'program', digest(i));
  trace.verified('program-19', target);
  const install = Array.from({length: 32}, wasm).concat(target);
  const report = trace.report('no-status', install, install.length);
  assert.equal(report.recent.length, 8);
  assert.equal(report.recent[0].sha256, digest(12));
  assert.equal(report.recent.at(-1)?.phase, 'verified');
  const formatted = formatPublishedReport(report);
  assert.match(formatted, /end=no-status/);
  assert.match(formatted, /earlier-images-omitted admission-scan-limited$/);
  assert.equal(formatPublishedReport({...report, arbitraryText: 'not-reported'}), formatted);
  assert.equal(formatPublishedReport({...report, index: digest(1) + '\n'}), '');
  assert.equal(formatPublishedReport({...report, end: 'extra\nmessage'}), '');
  assert.equal(formatPublishedReport({...report, recent: [...report.recent, report.recent[0]]}), '');
});
