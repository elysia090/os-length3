"""Independent integer ranges and inputs for the LP64 value fixtures."""
types={
    'i':('int',32,True,(0,1,-1,-2**31,2**31-1,8)),
    'u':('unsigned int',32,False,(0,1,8,2**31,2**32-1,2**31-1)),
    'l':('i64',64,True,(0,1,-1,-2**63,2**63-1,2**32,-2**32,8)),
    'w':('u64',64,False,(0,1,8,2**32,2**63,2**64-1,2**32-1,2**32+1)),
}

def model(lt,rt):
    # Derive from representable ranges, not Cozaic's type encoding.
    _,l,ls,_=types[lt]
    _,r,rs,_=types[rt]
    if ls==rs:return max(l,r),ls
    s,u=(l,r) if ls else (r,l)
    return (s,True) if 2**(s-1)-1>=2**u-1 else (max(l,r),False)

def ctype(k,value):
    _,n,signed,_=types[k]
    suffix=('' if signed else 'U')+('L' if n==64 else '')
    if signed and value==-2**(n-1):return f'(-{2**(n-1)-1}{suffix}-1{suffix})'
    return str(value)+suffix
