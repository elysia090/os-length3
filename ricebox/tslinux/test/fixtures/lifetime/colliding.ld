ENTRY(_start)
PHDRS {
 first PT_LOAD FILEHDR PHDRS FLAGS(5);
 one PT_LOAD FLAGS(5);
 two PT_LOAD FLAGS(5);
 stack PT_GNU_STACK FLAGS(6);
}
SECTIONS {
 . = 0x400000 + SIZEOF_HEADERS; .start : { *(.text.start) } :first
 . = 0x410100; .function_one : { *(.text.first) } :one
 . = 0x420103; .function_two : { *(.text.second) } :two
 /DISCARD/ : { *(.note*) *(.comment) }
}
