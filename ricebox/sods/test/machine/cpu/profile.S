.code32
.global _start,unsupported,architectural,skipped,nonresident
_start: jmp *%esi
unsupported: mov $1,%eax; rol $1,%eax; hlt
architectural: ud2
skipped: mov $1,%eax; jmp complete
    rol $1,%eax
complete: hlt
nonresident: mov 0x7fff000,%eax; hlt
