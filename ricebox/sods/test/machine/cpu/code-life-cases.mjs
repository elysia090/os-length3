// Expected words are values returned by the ordinary assembled guest functions.
// Work counters are asserted separately; they are never hardware oracles.
export const words=(bytes,n)=>Array.from({length:n},(_,i)=>bytes.readUInt32LE(4*i));
export const lifeCases=[
  ['warm_plain',[]],['warm_data',[]],['warm_neighbour',[]],['warm_nohit',[]],['warm_noncanonical',[]],
  ['alias_write',[37,37,99,73,73,99]],['self_fallthrough',[37,73]],['rep_alias_write',[37,37,99,73,73,99]],['ad_writes',[37,73,99]],['remap_resident',[37,37,73,37]],['remap_after_tlb_eviction',[37,37,73,37]],
  ['split_write',[0x00123425,88,0x23453425,88]],['leaf_4k',[37,73,37,73]],
  ['huge_2m',[37,73,37,73,73,37]],['huge_2m_evict',[37,73,37,73,73,37,37,37]],
  ['huge_1g',[37,73,37,73]],['huge_1g_evict',[37,73,37,73,0,0,37,37]],['rotate_slots',[2560]],
];
