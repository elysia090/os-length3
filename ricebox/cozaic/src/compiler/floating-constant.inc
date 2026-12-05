/* Convert source arithmetic to the target formats without the compiler host's
 * locale, rounding mode, long double format, or C library. */
typedef struct { U64 bits; U16 exponent; } RealBits;
typedef struct { U32 precision; I32 bias; } RealFormat;
static RealFormat real_format(U32 type){
    if(type==TY_FLOAT)return (RealFormat){24,127};
    if(type==TY_DOUBLE)return (RealFormat){53,1023};
    return (RealFormat){64,16383};
}
typedef struct {
    I32 scale;
    U32 base,first,last,point,bytes,type;
    int imaginary;
} RealSpelling;

static U32 real_spelling(U32 start,RealSpelling *out){
    const U32 base=source[start]=='0'&&(source[start+1]|32u)=='x'?16u:10u;
    U32 at=start+(base==16?2u:0u),first=at,point=0,digits=0;
    while(at<source_len){
        const U32 c=source[at];
        if(c=='.'&&!point)point=at+1u;
        else if(char_hex(c)<base)++digits;
        else break;
        ++at;
    }
    const U32 last=at,marker=(source[at]|32u)==(base==16?'p':'e');
    if(!point&&!marker)return 0;
    I32 exponent=0;
    if(marker){
        ++at;
        const int negative=source[at]=='-';
        if(negative||source[at]=='+')++at;
        const U32 begin=at;
        while(digit(source[at])){
            if(exponent<1000000)exponent=exponent*10+(I32)(source[at]-'0');
            ++at;
        }
        if(negative)exponent=-exponent;
        if(at==begin)digits=0;
    }
    U32 type=TY_DOUBLE;
    const U32 suffix=source[at]|32u;
    if(suffix=='f'||suffix=='l'){type=suffix=='f'?TY_FLOAT:TY_LDOUBLE;++at;}
    /* musl's _Complex_I uses the GNU floating imaginary suffix. */
    const int imaginary=(source[at]|32u)=='i'||(source[at]|32u)=='j';
    if(imaginary)++at;
    if(!digits||(base==16&&!marker)||pp_number_step(source,at,source_len)){
        fail(start,"invalid floating constant spelling");return 0;
    }
    exponent-=(I32)(point?last-point:0u)*(base==16?4:1);
    *out=(RealSpelling){exponent,base,first,last,point,at-start,type,imaginary};
    return at;
}

/* A binary80 rounding midpoint has at most 11,516 significant decimal
 * digits, even at the smallest subnormal. Retain 12,000 and a sticky bit. */
enum { REAL_DIGITS=12000, REAL_LIMBS=1920 };
typedef struct { U32 used,words[REAL_LIMBS]; } Magnitude;
static Magnitude real_left,real_right;
static void magnitude_set(Magnitude *n,U64 bits){
    n->used=bits>0xffffffffULL?2u:bits?1u:0u;
    n->words[0]=(U32)bits;n->words[1]=(U32)(bits>>32);
}
static void magnitude_mul(Magnitude *n,U32 factor,U32 add){
    U64 carry=add;
    for(U32 i=0;i<n->used;i++){
        carry+=(U64)n->words[i]*factor;
        n->words[i]=(U32)carry;carry>>=32;
    }
    if(carry)n->words[n->used++]=(U32)carry;
}
static U32 magnitude_bits(const Magnitude *n){
    return n->used?32u*n->used-(U32)__builtin_clz(n->words[n->used-1u]):0;
}
static U32 shifted_word(const Magnitude *n,U32 index,U32 words,U32 shift){
    if(index<words)return 0;
    index-=words;
    U32 value=index<n->used?n->words[index]<<shift:0;
    if(shift&&index&&index<=n->used)value|=n->words[index-1u]>>(32u-shift);
    return value;
}
static void magnitude_shift(Magnitude *n,U32 bits){
    if(!n->used||!bits)return;
    U32 size=(magnitude_bits(n)+bits+31u)/32u;
    for(U32 i=size;i;i--)n->words[i-1u]=shifted_word(n,i-1u,bits/32u,bits%32u);
    n->used=size;
}
static int magnitude_compare(const Magnitude *a,const Magnitude *b,U32 shift){
    const U32 bits=magnitude_bits(a),other=b->used?magnitude_bits(b)+shift:0;
    if(bits!=other)return bits<other?-1:1;
    for(U32 i=a->used;i;i--){
        const U32 x=a->words[i-1u],y=shifted_word(b,i-1u,shift/32u,shift%32u);
        if(x!=y)return x<y?-1:1;
    }
    return 0;
}
static void magnitude_subtract(Magnitude *a,const Magnitude *b,U32 shift){
    U64 borrow=0;
    for(U32 i=shift/32u;i<a->used;i++){
        const U64 x=a->words[i],y=(U64)shifted_word(b,i,shift/32u,shift%32u)+borrow;
        a->words[i]=(U32)(x-y);borrow=x<y;
    }
    while(a->used&&!a->words[a->used-1u])--a->used;
}
static void magnitude_power5(Magnitude *n,U32 power){
    while(power>=13){magnitude_mul(n,1220703125u,0);power-=13;}
    U32 tail=1;
    while(power--)tail*=5;
    if(tail!=1)magnitude_mul(n,tail,0);
}
static RealBits pack_real(U32 type,U64 bits,U32 exponent,int negative){
    if(type==TY_LDOUBLE)return (RealBits){bits,(U16)(exponent|(negative?0x8000u:0u))};
    const RealFormat format=real_format(type);
    const U32 fraction=format.precision-1u;
    return (RealBits){(bits&((1ULL<<fraction)-1u))|(U64)exponent<<fraction|
                      (U64)negative<<(type==TY_FLOAT?31u:63u),0};
}
static RealBits round_real(Magnitude *a,Magnitude *b,U32 type,I32 scale,int negative,int sticky){
    const RealFormat format=real_format(type);
    const I32 minimum=1-format.bias,maximum=format.bias;
    if(!a->used)return pack_real(type,0,0,negative);
    I32 estimate=(I32)magnitude_bits(a)-(I32)magnitude_bits(b);
    if(estimate>=0?magnitude_compare(a,b,(U32)estimate)<0:
                    magnitude_compare(b,a,(U32)-estimate)>0)--estimate;
    I32 exponent=estimate+scale;
    if(exponent>maximum)
        return pack_real(type,1ULL<<63,(U32)(2*format.bias+1),negative);
    if(exponent<minimum-(I32)format.precision)return pack_real(type,0,0,negative);
    const I32 shift=scale+(I32)format.precision-1-(exponent<minimum?minimum:exponent);
    if(shift>=0)magnitude_shift(a,(U32)shift);else magnitude_shift(b,(U32)-shift);
    U64 bits=0;
    I32 bit=(I32)magnitude_bits(a)-(I32)magnitude_bits(b);
    if(bit>63)bit=63;
    for(;bit>=0;--bit)if(magnitude_compare(a,b,(U32)bit)>=0){
        magnitude_subtract(a,b,(U32)bit);bits|=1ULL<<bit;
    }
    const U64 leading=1ULL<<(format.precision-1u);
    const int remainder=magnitude_compare(b,a,1);
    if(remainder<0||(remainder==0&&(sticky||(bits&1)))){
        if(bits==(leading-1u)+leading){bits=leading;++exponent;}
        else ++bits;
    }
    if(exponent>maximum)
        return pack_real(type,1ULL<<63,(U32)(2*format.bias+1),negative);
    const U32 biased=bits<leading?0:exponent<minimum?1u:(U32)(exponent+format.bias);
    return pack_real(type,bits,biased,negative);
}
static RealBits floating_constant(const RealSpelling *spell){
    Magnitude *a=&real_left;
    const U32 base=spell->base;
    const int binary=base==16;
    const U32 limit=binary?32u:REAL_DIGITS;
    magnitude_set(a,0);magnitude_set(&real_right,1);
    I32 scale=spell->scale;
    U32 retained=0,chunk=0,chunk_digits=0;
    int sticky=0;
    for(U32 i=spell->first;i<spell->last;i++){
        if(i+1u==spell->point)continue;
        const U32 digit=char_hex(source[i]);
        if(!retained&&!digit)continue;
        if(retained==limit){scale+=binary?4:1;sticky|=digit!=0;continue;}
        ++retained;
        chunk=chunk*base+digit;
        if(++chunk_digits==(binary?7u:9u)){
            magnitude_mul(a,binary?0x10000000u:1000000000u,chunk);
            chunk=chunk_digits=0;
        }
    }
    if(chunk_digits){
        U32 factor=1;
        while(chunk_digits--)factor*=base;
        magnitude_mul(a,factor,chunk);
    }
    if(!binary&&retained){
        const I32 order=scale+(I32)retained;
        if(order>5000)return pack_real(spell->type,1ULL<<63,(U32)(2*real_format(spell->type).bias+1),0);
        if(order < -5000)return (RealBits){0};
        if(scale>=0)magnitude_power5(a,(U32)scale);
        else magnitude_power5(&real_right,(U32)-scale);
    }
    return round_real(a,&real_right,spell->type,scale,0,sticky);
}

enum RealClass { REAL_FINITE, REAL_INFINITY, REAL_NAN };
typedef struct {
    U64 magnitude;
    I32 scale;
    int negative;
    enum RealClass kind;
} UnpackedReal;
static UnpackedReal unpack_real(U32 type,RealBits value){
    const RealFormat format=real_format(type);
    const U32 fraction=format.precision-1u;
    const U32 maximum=(U32)(2*format.bias+1);
    const U32 field=type==TY_LDOUBLE?value.exponent:(U32)(value.bits>>fraction);
    const U32 exponent=field&maximum;
    const U64 leading=1ULL<<fraction;
    const U64 payload=value.bits&(leading-1u);
    return (UnpackedReal){payload|(exponent?leading:0),
            (I32)(exponent?exponent:1u)-format.bias-(I32)fraction,
            (field&(maximum+1u))!=0,
            exponent!=maximum?REAL_FINITE:payload?REAL_NAN:REAL_INFINITY};
}
static RealBits real_special(U32 type,enum RealClass kind,int negative){
    const RealFormat format=real_format(type);
    U64 value=1ULL<<(format.precision-1u);
    if(kind==REAL_NAN)value|=value>>1;
    return pack_real(type,value,(U32)(2*format.bias+1),negative);
}
static RealBits flip_real_sign(U32 type,RealBits value){
    if(type==TY_LDOUBLE)value.exponent^=0x8000u;
    else value.bits^=1ULL<<(type==TY_FLOAT?31:63);
    return value;
}
static void magnitude_add(Magnitude *a,const Magnitude *b){
    const U32 left=a->used,size=left>b->used?left:b->used;
    U64 carry=0;
    for(U32 i=0;i<size;i++){
        if(i<left)carry+=a->words[i];
        if(i<b->used)carry+=b->words[i];
        a->words[i]=(U32)carry;carry>>=32;
    }
    a->used=size;
    if(carry)a->words[a->used++]=(U32)carry;
}
static void magnitude_product(Magnitude *out,U64 a,U64 b){
    const U64 low=(U64)(U32)a*(U32)b,high=(a>>32)*(b>>32);
    const U64 cross1=(a>>32)*(U32)b,cross2=(U64)(U32)a*(b>>32);
    const U64 middle=(low>>32)+(U32)cross1+(U32)cross2;
    const U64 upper=high+(cross1>>32)+(cross2>>32)+(middle>>32);
    out->words[0]=(U32)low;out->words[1]=(U32)middle;
    out->words[2]=(U32)upper;out->words[3]=(U32)(upper>>32);
    out->used=4;
    while(out->used&&!out->words[out->used-1u])--out->used;
}
static RealBits add_real(U32 type,UnpackedReal a,UnpackedReal b){
    if(a.kind==REAL_INFINITY||b.kind==REAL_INFINITY){
        if(a.kind==b.kind&&a.negative!=b.negative)return real_special(type,REAL_NAN,1);
        return real_special(type,REAL_INFINITY,a.kind==REAL_INFINITY?a.negative:b.negative);
    }
    const I32 scale=a.scale<b.scale?a.scale:b.scale;
    Magnitude *left=&real_left,*right=&real_right;
    magnitude_set(left,a.magnitude);magnitude_shift(left,(U32)(a.scale-scale));
    magnitude_set(right,b.magnitude);magnitude_shift(right,(U32)(b.scale-scale));
    int negative=a.negative;
    if(a.negative==b.negative)magnitude_add(left,right);
    else{
        const int order=magnitude_compare(left,right,0);
        if(!order)return (RealBits){0};
        if(order<0){left=&real_right;right=&real_left;negative=b.negative;}
        magnitude_subtract(left,right,0);
    }
    magnitude_set(right,1);
    return round_real(left,right,type,scale,negative,0);
}
static RealBits arithmetic_real(U32 type,U32 op,RealBits left,RealBits right){
    UnpackedReal a=unpack_real(type,left),b=unpack_real(type,right);
    if(a.kind==REAL_NAN||b.kind==REAL_NAN)
        return real_special(type,REAL_NAN,a.kind==REAL_NAN?a.negative:b.negative);
    if(op=='-')b.negative=!b.negative;
    if(op=='+'||op=='-')return add_real(type,a,b);
    const int negative=a.negative!=b.negative;
    if(op=='*'){
        if(a.kind==REAL_INFINITY||b.kind==REAL_INFINITY)
            return a.magnitude&&b.magnitude?real_special(type,REAL_INFINITY,negative):
                                            real_special(type,REAL_NAN,1);
        magnitude_product(&real_left,a.magnitude,b.magnitude);
        magnitude_set(&real_right,1);
        return round_real(&real_left,&real_right,type,a.scale+b.scale,negative,0);
    }
    if((a.kind==REAL_INFINITY&&b.kind==REAL_INFINITY)||(!a.magnitude&&!b.magnitude))
        return real_special(type,REAL_NAN,1);
    if(a.kind==REAL_INFINITY||!b.magnitude)return real_special(type,REAL_INFINITY,negative);
    if(b.kind==REAL_INFINITY)return pack_real(type,0,0,negative);
    magnitude_set(&real_left,a.magnitude);magnitude_set(&real_right,b.magnitude);
    return round_real(&real_left,&real_right,type,a.scale-b.scale,negative,0);
}
static int compare_real_constants(U32 type,U32 op,RealBits left,RealBits right){
    const UnpackedReal a=unpack_real(type,left),b=unpack_real(type,right);
    if(a.kind==REAL_NAN||b.kind==REAL_NAN)return op==T_NE;
    int order=0;
    if(a.magnitude||b.magnitude){
        if(a.negative!=b.negative)order=a.negative?-1:1;
        else{
            if(a.scale!=b.scale)order=a.scale<b.scale?-1:1;
            else if(a.magnitude!=b.magnitude)order=a.magnitude<b.magnitude?-1:1;
            if(a.negative)order=-order;
        }
    }
    switch(op){
    case T_EQ:return !order;
    case T_NE:return order!=0;
    case '<':return order<0;
    case '>':return order>0;
    case T_LE:return order<=0;
    default:return order>=0;
    }
}
