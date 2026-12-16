pub fn flags(old:u64,l:u64,r:u64,width:u32,sub:bool,logic:bool)->u64 {
    let modulus=1u128<<width;
    let a=u128::from(l)&(modulus-1);
    let b=u128::from(r)&(modulus-1);
    let raw=if logic {a&b} else if sub {modulus+a-b} else {a+b};
    let result=raw&(modulus-1);
    let msb=modulus/2;
    let signed=|a:u128|if a<msb {a as i128} else {a as i128-modulus as i128};
    let true_signed=if sub {signed(a)-signed(b)} else {signed(a)+signed(b)};
    let carry=if sub {a<b} else {raw>=modulus};
    let aux=if sub {a%16<b%16} else {a%16+b%16>=16};
    (old&!if logic {0x8c5} else {0x8d5})
        |u64::from(!logic&&carry)
        |(u64::from((result as u8).count_ones()%2==0)<<2)
        |(u64::from(!logic&&aux)<<4)
        |(u64::from(result==0)<<6)
        |(u64::from(result>=msb)<<7)
        |(u64::from(!logic&&!( -(msb as i128)..msb as i128).contains(&true_signed))<<11)
}
