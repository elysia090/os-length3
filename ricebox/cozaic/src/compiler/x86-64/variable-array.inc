/* Captured extents take fixed frame homes. Runtime objects use a
 * separately aligned stack span and save its entry stack pointer. */
enum { DYNAMIC_SCOPE_CAP=384 };
typedef struct { U32 parent,checkpoint; } DynamicScope;
static DynamicScope dynamic_scopes[DYNAMIC_SCOPE_CAP];
static U32 ndynamic_scopes;

static U32 runtime_home(U32 type,U32 site){
    const U64 extent=array_type(type)?array_extent(type):0;
    if(!variable_extent(extent)||extent==ARRAY_PROTOTYPE||(U32)extent>=nruntime_extents){
        fail(tok[site].offset,"variable array bound is unavailable");return 0;
    }
    return runtime_extents[(U32)extent].home;
}

static void require_runtime_flag(Buf *b,U32 opcode){
    op4(b,opcode,2,0x0f,0x0b); /* skip UD2 when the extent is valid */
}

static void runtime_bounds(Build *x,Buf *b,U32 first,U32 last,U32 group){
    for(U32 i=first;i<last&&!errmsg;i++){
        const RuntimeExtent *bound=runtime_extents+i;
        if(bound->group!=group)continue;
        if(bound->node)emit_as(x,b,bound->node,TY_ULONG,0,0);
        else if(bound->count<=UINT32_MAX)imm(b,(U32)bound->count);
        else{op2(b,0x48,0xb8);le64(b,bound->count);}
        op3(b,0x48,0x85,0xc0);
        require_runtime_flag(b,0x7f); /* strictly positive */
        const U32 element=unqualified(bound->element);
        if(runtime_array(element)){
            op4(b,0x48,0x0f,0xaf,0x85);le32(b,runtime_home(element,bound->site));
            require_runtime_flag(b,0x71); /* fits signed LP64 */
        }else{
            const U64 width=object_size(element);
            if(width!=1){
                scale_index(b,width);
                require_runtime_flag(b,0x71);
            }
        }
        frame_store(b,0,bound->home,8);
    }
}
static void dynamic_object(Buf *b,const Var *v){
    frame_store(b,4,v->area,8); /* previous RSP */
    frame_load(b,runtime_home(v->ty,v->name),8,0);
    op4(b,0x48,0x83,0xc0,15);
    require_runtime_flag(b,0x71);
    op4(b,0x48,0x83,0xe0,0xf0);
    op3(b,0x48,0x29,0xc4); /* sub rsp,rax */
    if(v->alignment>16){op3(b,0x48,0x81,0xe4);le32(b,0u-v->alignment);}
    frame_store(b,4,v->offset,8); /* aligned start of the new object */
}
static void enter_dynamic_scope(Build *x,U32 checkpoint,U32 site){
    if(ndynamic_scopes==DYNAMIC_SCOPE_CAP){
        fail(tok[site].offset,"too many variably modified declarations");return;
    }
    dynamic_scopes[ndynamic_scopes]=(DynamicScope){x->dynamic_scope,checkpoint};
    x->dynamic_scope=++ndynamic_scopes;
}

static U32 unwind_checkpoint(U32 from,U32 to,U32 site){
    U32 checkpoint=0;
    while(from!=to){
        if(!from){fail(tok[site].offset,"jump enters a variably modified scope");return 0;}
        const DynamicScope *scope=dynamic_scopes+from-1u;
        if(scope->checkpoint)checkpoint=scope->checkpoint;
        from=scope->parent;
    }
    return checkpoint;
}
static void restore_dynamic_stack(Buf *b,U32 checkpoint){
    if(checkpoint){op3(b,0x48,0x8b,0xa5);le32(b,checkpoint);}
}
static void leave_dynamic_scope(Build *x,Buf *b,U32 before){
    if(x->dynamic_scope!=before&&!errmsg)
        restore_dynamic_stack(b,unwind_checkpoint(x->dynamic_scope,before,pos));
    x->dynamic_scope=before;
}
static void multiply_runtime_stride(Buf *b,U32 pointer,U32 site){
    op4(b,0x48,0x0f,0xaf,0x85);
    le32(b,runtime_home(unqualified(pointed_type(pointer)),site));
}
