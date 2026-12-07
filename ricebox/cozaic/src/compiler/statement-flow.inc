/* Function-local labels and structured branches. */
enum { LABEL_CAP=256,GOTO_CAP=1024,CASE_CAP=1024 };
typedef struct { U32 name,address,scope; } StatementLabel;
typedef struct { U32 target,patch,site,scope; } GotoPatch;
static StatementLabel labels[LABEL_CAP];
static GotoPatch goto_patches[GOTO_CAP];
static U32 nlabels,ngotos;

typedef struct { U64 value; U32 address,site; } SwitchCase;
struct Switch {
    Switch *outer;
    U32 type,first,fallback,scope;
};
static SwitchCase switch_cases[CASE_CAP];
static U32 ncases;

static U32 statement_label(U32 name){
    for(U32 i=0;i<nlabels;i++)if(names(name,labels[i].name))return i;
    if(nlabels==LABEL_CAP){fail(tok[name].offset,"too many statement labels");return 0;}
    labels[nlabels]=(StatementLabel){.name=name,.address=NO_PATCH};
    return nlabels++;
}

static void goto_statement(Build *x,Buf *b){
    const U32 name=need(T_ID,"expected goto label");
    need(';',"expected ; after goto");
    if(errmsg)return;
    if(ngotos==GOTO_CAP){fail(tok[name].offset,"too many goto statements");return;}
    const U32 target=statement_label(name);
    if(!errmsg)goto_patches[ngotos++]=(GotoPatch){target,jump(b),name,x->dynamic_scope};
}

static void resolve_gotos(Buf *b){
    for(U32 i=0;i<ngotos&&!errmsg;i++){
        const GotoPatch *patch=goto_patches+i;
        const StatementLabel *label=labels+patch->target;
        if(label->address==NO_PATCH){fail(tok[patch->site].offset,"undefined goto label");return;}
        const U32 checkpoint=unwind_checkpoint(patch->scope,label->scope,patch->site);
        if(checkpoint){
            branch_to(b,patch->patch,b->n);
            restore_dynamic_stack(b,checkpoint);
            branch_to(b,jump(b),label->address);
        }else branch_to(b,patch->patch,label->address);
    }
}

static void switch_label(Build *x,Buf *b,U32 site){
    Switch *selection=x->selection;
    if(!selection){fail(tok[site].offset,"switch label outside switch");return;}
    if(x->dynamic_scope!=selection->scope){
        fail(tok[site].offset,"switch label enters a variably modified scope");return;
    }
    if(tok[site].kind==T_DEFAULT){
        if(selection->fallback!=NO_PATCH){fail(tok[site].offset,"duplicate default label");return;}
        selection->fallback=b->n;
    }else{
        U64 value;
        if(!integer_constant_expression(x,&value,0,"expected integer constant case value"))return;
        if(ncases==CASE_CAP){fail(tok[site].offset,"too many case labels");return;}
        switch_cases[ncases++]=(SwitchCase){integer_bits(value,selection->type),b->n,site};
    }
    need(':',"expected : after switch label");
}

static void exchange_cases(SwitchCase *a,SwitchCase *b){
    const SwitchCase old=*a;*a=*b;*b=old;
}
static void sift_cases(SwitchCase *row,U32 index,U32 count,U64 order){
    for(U32 child=index*2u+1u;child<count;child=index*2u+1u){
        if(child+1u<count&&(row[child].value^order)<(row[child+1u].value^order))++child;
        if((row[index].value^order)>=(row[child].value^order))return;
        exchange_cases(row+index,row+child);index=child;
    }
}
static void sort_cases(SwitchCase *row,U32 count,int uns){
    const U64 order=uns?0:1ull<<63;
    for(U32 i=count/2u;i;)sift_cases(row,--i,count,order);
    for(U32 i=count;i>1;){
        exchange_cases(row,row+--i);
        sift_cases(row,0,i,order);
    }
}

static void switch_compare(Buf *b,U32 type,U64 bits){
    if(!wide_integer(type)){put(b,0x3d);le32(b,(U32)bits);}
    else if(integer_bits(bits,TY_INT)==bits){op2(b,0x48,0x3d);le32(b,(U32)bits);}
    else{
        op2(b,0x48,0xba);le64(b,bits);
        op3(b,0x48,0x39,0xd0); /* cmp rax,rdx */
    }
}
static void dispatch_cases(Buf *b,const SwitchCase *row,U32 count,U32 type,U32 fallback,U32 *done){
    if(errmsg)return;
    if(!count){
        if(fallback==NO_PATCH)pend(b,done);
        else branch_to(b,jump(b),fallback);
        return;
    }
    const U32 mid=count/2u;
    switch_compare(b,type,row[mid].value);
    branch_to(b,jump_flags(b,0x84),row[mid].address);
    if(count==1){dispatch_cases(b,row,0,type,fallback,done);return;}
    const U32 upper=jump_flags(b,unsigned_integer(type)?0x87u:0x8fu);
    dispatch_cases(b,row,mid,type,fallback,done);
    branch_to(b,upper,b->n);
    dispatch_cases(b,row+mid+1u,count-mid-1u,type,fallback,done);
}

static void statement(Build*,Buf*,U32,int,U32);

typedef struct {
    U32 names,tags,enum_types,name_scope,tag_scope,aliases,dynamic;
} StatementBlock;

static StatementBlock enter_statement_block(Build *x,U32 base){
    const StatementBlock block={x->vn,ntags,nenum_types,x->name_scope,x->tag_scope,
                                x->local_aliases,x->dynamic_scope};
    x->name_scope=base;
    x->tag_scope=ntags;
    return block;
}
static void leave_statement_block(Build *x,Buf *b,const StatementBlock *block){
    leave_dynamic_scope(x,b,block->dynamic);
    restore_locals(x,block->names);
    x->name_scope=block->name_scope;
    x->tag_scope=block->tag_scope;
    x->local_aliases=block->aliases;
    ntags=block->tags;nenum_types=block->enum_types;
}
static void associated_statement(Build *x,Buf *b,U32 depth){
    const U32 kind=cur();
    if(kind=='{'||kind==T_IF||kind==T_SWITCH||kind==T_WHILE||kind==T_FOR||kind==T_DO){
        statement(x,b,depth,0,0);return;
    }
    /* C17 6.8.4 and 6.8.5: an associated statement owns a block even without braces.
     * Compound and control statements already provide their own block. */
    const StatementBlock block=enter_statement_block(x,x->vn);
    statement(x,b,depth,0,0);
    leave_statement_block(x,b,&block);
}
static U32 open_control(Build *x,int loop){
    const U32 level=x->controls++;
    x->break_patch[level]=x->continue_patch[level]=NO_PATCH;
    x->loop_control[level]=(U8)loop;
    x->control_scope[level]=x->dynamic_scope;
    return level;
}
static void switch_statement(Build *x,Buf *b,U32 depth){
    const StatementBlock block=enter_statement_block(x,x->vn);
    need('(',"expected ( after switch");
    reset_expression();
    const U32 control=comma_expression(x,expression(x,1));
    integer_scalar(control);
    need(')',"expected ) after switch");
    if(errmsg){leave_statement_block(x,b,&block);return;}
    const U32 type=promote(ast[control].ty);
    emit_as(x,b,control,type,0,1);
    const U32 dispatch=jump(b),level=open_control(x,0);
    Switch selection={.outer=x->selection,.type=type,.first=ncases,.fallback=NO_PATCH,
                      .scope=x->dynamic_scope};
    x->selection=&selection;
    associated_statement(x,b,depth+1u);
    if(!errmsg){
        pend(b,&x->break_patch[level]);
        branch_to(b,dispatch,b->n);
        SwitchCase *rows=switch_cases+selection.first;
        const U32 count=ncases-selection.first;
        sort_cases(rows,count,unsigned_integer(type));
        for(U32 i=1;i<count&&!errmsg;i++)if(rows[i-1u].value==rows[i].value){
            const U32 site=rows[i-1u].site>rows[i].site?rows[i-1u].site:rows[i].site;
            fail(tok[site].offset,"duplicate case value");
        }
        dispatch_cases(b,rows,count,type,selection.fallback,&x->break_patch[level]);
        resolve(b,x->break_patch[level],b->n);
    }
    ncases=selection.first;x->selection=selection.outer;--x->controls;
    leave_statement_block(x,b,&block);
}
static void do_statement(Build *x,Buf *b,U32 depth){
    const StatementBlock block=enter_statement_block(x,x->vn);
    const U32 start=b->n,level=open_control(x,1);
    associated_statement(x,b,depth+1u);
    resolve(b,x->continue_patch[level],b->n);
    need(T_WHILE,"expected while after do statement");
    need('(',"expected ( after while");
    const BranchTest test=condition(x,b,NO_TYPE);
    need(')',"expected ) after do condition");
    need(';',"expected ; after do statement");
    if(!errmsg){
        branch_to(b,jump_if(b,test.opcode^1u,test.subject),start);
        resolve(b,x->break_patch[level],b->n);
    }
    --x->controls;
    leave_statement_block(x,b,&block);
}
