import { ADD, SUB, AND, OR, XOR, regionModule } from './wasm-fixture.mjs';

// Expected eligibility is part of the corpus, not calculated by the loader.
const cases = [
  // id                           src         dst       count  admit  opcode/immediate pairs
  ['empty-arbitrary'            , 0xffffffff, 0xfffffffe,          0, 1, []],
  ['one-identity'               ,          4,      65532,          1, 1, []],
  ['one-last-source'            ,      65532,          0,          1, 1, [[XOR, 0x80ff015a]]],
  ['forward-add'                ,         16,        256,         35, 1, [[ADD, 0x745]]],
  ['backward-sub'               ,        400,         32,         64, 1, [[SUB, 0x80000007]]],
  ['adjacent-forward'           ,          0,         16,          4, 1, [[AND, 0x0000ff00], [OR, 0x88002200]]],
  ['adjacent-backward'          ,         64,         32,          8, 1, [[XOR, 3], [ADD, 1]]],
  ['in-place'                   ,       1024,       1024,         97, 1, [[XOR, 0xa0000005]]],
  ['full-in-place'              ,          0,          0,      16384, 1, [[ADD, -1], [AND, 0x7f2a00c9]]],
  ['half-page-disjoint'         ,      32768,          0,       8192, 1, [[OR, 0x80000000], [SUB, 9]]],
  ['wrapping-add-result'        ,         32,        256,          3, 1, [[ADD, -1]]],
  ['empty-delta1'               ,          0,          4,          0, 1, [[ADD, 1]]],
  ['delta1-count1'              ,      65528,      65532,          1, 1, [[OR, 5]]],
  ['delta2-count1'              ,          0,          8,          1, 1, [[XOR, 7]]],
  ['delta2-count2'              ,      65520,      65528,          2, 1, [[XOR, 7]]],
  ['reject-delta1-count2'       ,         64,         68,          2, 0, [[ADD, 1]]],
  ['reject-delta2-count3'       ,         64,         72,          3, 0, [[ADD, 1]]],
  ['delta3-count3'              ,          0,         12,          3, 1, [[ADD, 1]]],
  ['delta3-count4'              ,          0,         12,          4, 1, [[ADD, 1]]],
  ['delta4-forward-overlap'     ,         16,         32,         11, 1, [[SUB, 3]]],
  ['delta3-recurrent-page'      ,          0,         12,      16381, 1, [[ADD, 7], [XOR, 0x82000103]]],
  ['reverse-overlap-near'       ,         68,         64,          9, 1, [[ADD, 1]]],
  ['reverse-overlap-page-end'   ,      65424,      65408,         28, 1, [[XOR, -1], [SUB, 9]]],
  ['reject-unaligned-src'       ,          1,         80,          2, 0, [[AND, 0xff]]],
  ['reject-unaligned-dst'       ,         80,          1,          2, 0, [[AND, 0xff]]],
  ['reject-end-src'             ,      65532,          0,          2, 0, [[OR, 0x1000]]],
  ['reject-end-dst'             ,          0,      65532,          2, 0, [[OR, 0x1000]]],
  ['reject-address-wrap'        , 0xfffffffc,          0,          2, 0, []],
  ['reject-count-cap'           ,          0,          0,      16385, 0, [[SUB, 1]]],
  ['reject-count-high'          ,          0,          0, 0x80000000, 0, [[SUB, 1]]],
];

export const corpus = () => cases.map(([id, src, dst, count, admitted, pairs]) =>
  ({ id, src, dst, count, admitted, bytes: regionModule(pairs) }));
