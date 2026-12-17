//! Scoped 4-level access authority. Only ordinary present, cache-default
//! 4-KiB and 2-MiB mappings are admitted; this is not guest fault delivery.

use super::{PAGE, PHYSICAL_BITS, claim};
use std::ops::Range;

const P:u64 = 1;
const RW:u64 = 1<<1;
const US:u64 = 1<<2;
const A:u64 = 1<<5;
const D:u64 = 1<<6;
const PS:u64 = 1<<7;
const G:u64 = 1<<8;
const COMMON:u64 = P|RW|US|A|D; // Bit 6 is ignored on nonleaves.
const TABLE:u64 = ((1<<PHYSICAL_BITS)-1)&!0xfff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level { Pml4, Pdpt, Pd, Pt }

impl Level {
    const ALL:[Self;4]=[Self::Pml4,Self::Pdpt,Self::Pd,Self::Pt];

    fn shift(self)->u32 {
        match self {Self::Pml4=>39,Self::Pdpt=>30,Self::Pd=>21,Self::Pt=>12}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageError {
    Root(u32),
    Noncanonical(u64),
    TableRam { level:Level,address:u64 },
    NotPresent { level:Level,address:u64 },
    OutsideBits { level:Level,bits:u64 },
    TargetRam(u64),
    FetchAliasesTable(u32),
    DataAliasesTable(u32),
    WriteDenied { level:Level },
}

#[derive(Clone,Copy)]
pub(crate) enum Access { Fetch, Read, Write { wp:bool } }

/// One owned 4-KiB subpage and its exact table authority and A/D updates.
pub(crate) struct AccessPage {
    physical:u32,
    tables:[Option<u32>;4],
    marks:[Option<(u32,u8)>;4],
}

impl AccessPage {
    pub(crate) fn physical(&self)->u32 { self.physical }
    pub(crate) fn table_page(&self,page:u32)->bool { self.tables.contains(&Some(page)) }
    pub(crate) fn marks(&self)->impl Iterator<Item=(u32,u8)>+'_ {
        self.marks.iter().copied().flatten()
    }
}

/// Walk live owned physical bytes, not a host pointer or identity map.
/// Successful reads have three entries for 2 MiB and four for 4 KiB.
pub(crate) fn access_page(root:u32,linear:u64,access:Access,mut read:impl FnMut(Range<u32>)->[u8;8])
    -> Result<AccessPage,PageError>
{
    if root & (PAGE-1) != 0 { return Err(PageError::Root(root)); }
    if !matches!(linear>>47,0|0x1ffff) { return Err(PageError::Noncanonical(linear)); }

    let mut table=u64::from(root);
    let mut visited=[None;4];
    let mut marks=[None;4];
    let mut read_only=None;
    for (i,level) in Level::ALL.into_iter().enumerate() {
        let shift=level.shift();
        let at=table+8*((linear>>shift)&511);
        let phys=u32::try_from(at).map_err(|_|PageError::TableRam{level,address:at})?;
        let interval=claim(phys,8).map_err(|_|PageError::TableRam{level,address:at})?;
        let bytes=read(interval);
        let value=u64::from_le_bytes(bytes);
        if value&P==0 { return Err(PageError::NotPresent{level,address:at}); }

        let huge=level==Level::Pd && value&PS!=0;
        let leaf=huge || level==Level::Pt;
        let mask=if huge {TABLE & !((1<<21)-1)} else {TABLE};
        let extras=if leaf { G|(if huge {PS} else {0}) } else {0};
        let bits=value & !(mask|COMMON|extras);
        if bits!=0 { return Err(PageError::OutsideBits{level,bits}); }
        visited[i]=Some(phys & !(PAGE-1));
        if value&RW==0 && read_only.is_none() { read_only=Some(level); }
        let bits=A|if leaf && matches!(access,Access::Write {..}) {D} else {0};
        if value&bits!=bits { marks[i]=Some((phys,bytes[0]|bits as u8)); }

        if leaf {
            if let (Access::Write {wp:true},Some(level))=(access,read_only) {
                return Err(PageError::WriteDenied {level});
            }
            let offset=linear & ((1<<shift)-1) & !u64::from(PAGE-1);
            let target=(value&mask)|offset;
            let physical=u32::try_from(target).map_err(|_|PageError::TargetRam(target))?;
            claim(physical,PAGE as usize).map_err(|_|PageError::TargetRam(target))?;
            if visited.contains(&Some(physical)) {
                // Do not conflate the transaction's data or code with
                // the table bytes that authorize its access.
                return Err(match access {
                    Access::Fetch=>PageError::FetchAliasesTable(physical),
                    _=>PageError::DataAliasesTable(physical),
                });
            }
            return Ok(AccessPage {physical,tables:visited,marks});
        }
        table=value&TABLE;
    }
    unreachable!("the final level is a leaf")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_slots_leaf_offsets_and_counts_with_every_index_live() {
        for top in [42u64, 511] {
            for huge in [false,true] {
                let high=if top==511 { 0xffff_0000_0000_0000 } else {0};
                let linear=high|(top<<39)|(7<<30)|(11<<21)|(19<<12)|0xabc;
                let frame=0x600000u64;
                let path=[
                    (0x10000+8*top as u32,0x11007u64),(0x11000+8*7,0x12007),
                    (0x12000+8*11,if huge {frame|0x183} else {0x13007}),
                    (0x13000+8*19,frame|0x43), // already dirty
                ];
                let mut slots=Vec::new();
                let map=access_page(0x10000,linear,Access::Fetch,|span|{
                    let (at,value)=path[slots.len()];
                    assert_eq!(span,at..at+8);
                    slots.push(at);
                    value.to_le_bytes()
                }).unwrap();
                assert_eq!(slots.len(),if huge {3} else {4});
                assert_eq!(map.physical(),frame as u32+if huge {19*4096} else {0});
                assert_eq!(map.marks().collect::<Vec<_>>(),path[..slots.len()].iter()
                    .map(|&(at,value)|(at,value as u8|0x20)).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn a_failed_lookup_never_observes_any_deeper_entry() {
        for failed in 0..4 {
            let mut reads=0;
            let result=access_page(0x10000,0,Access::Fetch,|_span|{
                let value=if reads==failed {1u64<<63} else {0x11000+4096*reads as u64+7};
                reads+=1;
                value.to_le_bytes()
            });
            assert_eq!(reads,failed+1);
            assert_eq!(result.err(),Some(PageError::NotPresent{
                level:Level::ALL[failed],address:0x10000+4096*failed as u64,
            }));
        }
        for (root,linear,why) in [(0x10001,0,PageError::Root(0x10001)),
            (0x10000,1u64<<47,PageError::Noncanonical(1u64<<47))]
        {
            let result=access_page(root,linear,Access::Fetch,|_|panic!("invalid root/VA consumed an entry"));
            assert_eq!(result.err(),Some(why));
        }
    }
}
