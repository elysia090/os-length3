import {assemble as link} from './native-oracle.ts';

// A minimal boot protocol header with a protected payload. No distribution,
// firmware, QEMU, assembler or network is needed to check the board handoff.
export const entry = 1 << 20;
export const ramBytes = 4 << 20;
export function kernel(code: number[]) {
  const image = Buffer.alloc(5 * 512 + Math.max(512, Math.ceil(code.length / 512) * 512));
  image.writeUInt32LE((image.length - 5 * 512) / 16, 0x1f4);
  image.writeUInt16LE(0xaa55, 0x1fe);
  image[0x201] = 0x66;
  image.write('HdrS', 0x202);
  image.writeUInt16LE(0x20c, 0x206);
  image[0x211] = 1;
  image.writeUInt32LE(ramBytes - 1, 0x22c);
  image.writeUInt32LE(4096, 0x230);
  image[0x234] = image[0x236] = 1;
  image.writeUInt32LE(32, 0x238);
  image.writeUInt32LE(entry, 0x258);
  image.writeUInt32LE(entry, 0x260);
  image.set(code, 5 * 512);
  return image;
}


// Identity-map 4 MiB (the upper half user), load a flat GDT and enter
// 64-bit kernel mode at `body`.
export function longMode(body: string) {
  const {elf: payload} = link(`.text
    .code32
    movl $0x2007,0x1000
    movl $0x3007,0x2000
    movl $0x83,0x3000
    movl $0x200087,0x3008
    lgdt gdtr
    mov $0x20,%eax
    mov %eax,%cr4
    mov $0x1000,%eax
    mov %eax,%cr3
    mov $0xc0000080,%ecx
    mov $0x101,%eax
    xor %edx,%edx
    wrmsr
    mov $0x80010011,%eax
    mov %eax,%cr0
    pushl $16
    pushl $kernel64
    lret
  .code64
  kernel64:
    ${body}
  gdt:
    .quad 0, 0, 0x00af9b000000ffff, 0x00cf93000000ffff, 0
    .quad 0x00cff3000000ffff, 0x00affb000000ffff, 0x0000890500000067, 0
  gdtr: .short gdtr-gdt-1
    .long gdt
  idtr: .short 4095
    .quad 0x6000
  `, `OUTPUT_FORMAT(binary)
  SECTIONS { . = ${entry}; .text : { *(.text) } }`);
  return kernel([...payload]);
}
