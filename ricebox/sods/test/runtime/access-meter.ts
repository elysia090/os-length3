// Test-only metering of the real cold-syscall access boundary. The linker map
// names the function; exact ABI and body bytes authenticate that choice. No
// production export, guest register, permission decision or output is replaced.
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import {parseMeterIdentity} from './loader-meter.ts';

const hash = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');
function leb(value: number) {
  const bytes = [];
  do {
    const byte = value & 127;
    value = Math.floor(value / 128);
    bytes.push(byte | (value ? 128 : 0));
  } while (value);
  return bytes;
}
const section = (kind: number, bytes: Uint8Array) => Buffer.concat([
  Buffer.from([kind, ...leb(bytes.length)]), bytes,
]);

export function meterFunction(input: Uint8Array, argsWanted: readonly number[], resultsWanted: readonly number[]) {
  // The fixture selector names checked guest access, not the Rust ABI.
  assert.deepEqual(argsWanted, [0x7e, 0x7e, 0x7f]);
  assert.deepEqual(resultsWanted, [0x7f]);
  const meterPath=process.env.SODS_SYSCALL_METER;
  assert(meterPath,'expected the checked syscall meter identity');
  const identity=parseMeterIdentity(readFileSync(meterPath,'utf8'));
  const bytes = Buffer.from(input), sections = [], types = [], functions = [];
  let at = 8, globalCount: number|undefined, found = -1;
  function uint() {
    let value = 0, shift = 0, byte;
    do {
      byte = bytes[at++];
      value += (byte & 127) * 2 ** shift;
      shift += 7;
    } while (byte & 128);
    return value;
  }
  while (at < bytes.length) {
    const start = at, kind = bytes[at++], length = uint(), begin = at, end = at + length;
    if (kind === 1) {
      let count = uint();
      while (count--) {
        assert.equal(bytes[at++], 0x60);
        const argsLength = uint(), args = [...bytes.subarray(at, at + argsLength)];
        at += argsLength;
        const resultsLength = uint(), results = [...bytes.subarray(at, at + resultsLength)];
        at += resultsLength;
        types.push({args, results});
      }
    } else if (kind === 2) {
      let count = uint();
      while (count--) {
        const moduleLength = uint(); at += moduleLength;
        const nameLength = uint(); at += nameLength;
        assert.equal(bytes[at++], 0, 'raw image imports functions, not globals');
        uint();
      }
    } else if (kind === 3) {
      let count = uint();
      while (count--) functions.push(uint());
    } else if (kind === 6) {
      globalCount = uint();
    } else if (kind === 10) {
      const count = uint();
      for (let i = 0; i < count; i++) {
        const length = uint(), body = bytes.subarray(at, at + length);
        at += length;
        if (hash(body) === identity.bodySha256) {
          assert.equal(found, -1, 'unique real helper body');
          found = i;
        }
      }
    }
    sections.push({kind, start, begin, end});
    at = end;
  }
  assert.ok(found >= 0);
  assert.equal(found, identity.definedFunction);
  assert.deepEqual(types[functions[found]], {args: identity.args, results: identity.results});
  assert.deepEqual(identity.args, [0x7f, 0x7f, 0x7e, 0x7f, 0x7f]);
  assert.equal(identity.lengthParameter, 3);
  assert.equal(identity.accessParameter, 4);
  assert(typeof globalCount==='number' && Number.isSafeInteger(globalCount));

  const increment = (global: number, value: readonly number[]) => [
    0x23, ...leb(global), ...value, 0x7c, 0x24, ...leb(global),
  ];
  const width = [0x20, 3, 0xad]; // zero-extend the actual usize width parameter
  const meter = Buffer.from([
    ...increment(globalCount, [0x42, 1]),
    0x20, 4, 0x41, 1, 0x46, 0x04, 0x40,
    ...increment(globalCount + 1, width),
    0x05, 0x20, 4, 0x41, 2, 0x46, 0x04, 0x40,
    ...increment(globalCount + 2, width),
    0x0b, 0x0b,
  ]);
  const output = [bytes.subarray(0, 8)];
  for (const part of sections) {
    at = part.begin;
    if (part.kind === 6) {
      const count = uint();
      assert.equal(count, globalCount);
      const zeroI64 = [0x7e, 1, 0x42, 0, 0x0b];
      output.push(section(6, Buffer.concat([
        Buffer.from(leb(count + 3)), bytes.subarray(at, part.end),
        Buffer.from([...zeroI64, ...zeroI64, ...zeroI64]),
      ])));
    } else if (part.kind === 7) {
      const count = uint(), extra = [];
      const names = ['__test_syscall_count', '__test_read_width', '__test_write_width'];
      for (const [i, name] of names.entries()) {
        const text = Buffer.from(name);
        extra.push(Buffer.from([...leb(text.length), ...text, 3, ...leb(globalCount + i)]));
      }
      output.push(section(7, Buffer.concat([
        Buffer.from(leb(count + 3)), bytes.subarray(at, part.end), ...extra,
      ])));
    } else if (part.kind === 10) {
      const count = uint(), bodies = [Buffer.from(leb(count))];
      for (let i = 0; i < count; i++) {
        const length = uint(), begin = at, end = at + length;
        if (i === found) {
          const groups = uint();
          for (let j = 0; j < groups; j++) {
            assert.ok(uint() > 0);
            assert.ok([0x7e, 0x7f, 0x7d, 0x7c].includes(bytes[at++]));
          }
          bodies.push(Buffer.from(leb(length + meter.length)),
            bytes.subarray(begin, at), meter, bytes.subarray(at, end));
        } else {
          bodies.push(Buffer.from(leb(length)), bytes.subarray(begin, end));
        }
        at = end;
      }
      output.push(section(10, Buffer.concat(bodies)));
    } else {
      output.push(bytes.subarray(part.start, part.end));
    }
  }
  return Buffer.concat(output);
}
