ENTRY(_start)
PHDRS {
  headers PT_LOAD FILEHDR PHDRS FLAGS(4);
  code PT_LOAD FLAGS(5);
#ifdef PIE
  data PT_LOAD FLAGS(6);
  dyn PT_DYNAMIC FLAGS(6);
#endif
  partial PT_LOAD FLAGS(4);
  pure PT_LOAD FLAGS(4);
  stack PT_GNU_STACK FLAGS(6);
}
SECTIONS {
#ifdef PIE
  . = SIZEOF_HEADERS;
#else
  . = 0x240000 + SIZEOF_HEADERS;
#endif
  .note_head : { BYTE(0); } :headers
  .gnu.hash : { *(.gnu.hash) } :headers
  .hash : { *(.hash) } :headers
  .dynsym : { *(.dynsym) } :headers
  .dynstr : { *(.dynstr) } :headers
  . = ALIGN(4096);
  .text : { *(.text) } :code
#ifdef PIE
  . = ALIGN(4096);
  .dynamic : { *(.dynamic) } :data :dyn
#endif
  . = ALIGN(4096);
  .marker : { *(.marker) } :partial
  .tail (NOLOAD) : { *(.tail) } :partial
  . = ALIGN(4096);
  .pure (NOLOAD) : { *(.pure) } :pure
  .after 0 (INFO) : { *(.after) }
  /DISCARD/ : { *(.note*) *(.comment) }
}
