//! Runs single instructions on this processor.
pub struct Page(*mut u8);

/// What an SSE or MMX instruction can read or change.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vectors {
    pub xmm: [[u8; 16]; 2],
    pub mm: [[u8; 8]; 2],
    pub mxcsr: u32,
    pub plain: u32,
    pub general: [u64; 2],
    pub flags: u64,
    pub memory: [u8; 16],
}

impl Page {
    pub fn new() -> Self {
        let page: isize;
        unsafe {
            std::arch::asm!("syscall", inlateout("rax") 9isize => page, in("rdi") 0, in("rsi") 4096, in("rdx") 7,
                in("r10") 0x22, in("r8") -1isize, in("r9") 0, out("rcx") _, out("r11") _);
        }
        assert!(page > 0);
        Self(page as *mut u8)
    }

    fn write(&self, parts: &[&[u8]]) {
        let all = parts.concat();
        unsafe { std::ptr::copy_nonoverlapping(all.as_ptr(), self.0, all.len()); }
    }

    /// From and to the image of FNSAVE, with a memory operand at [RDX].
    pub fn x87(&self, code: &[u8], from: &[u8; 108], memory: &mut [u8; 16], flags: &mut u64) -> [u8; 108] {
        let mut to = [0u8; 108];
        // frstor [rdi]; push [rcx]; popfq; code; pushfq; pop [rcx]; fnsave [rsi]; ret
        self.write(&[&[0xdd, 0x27, 0xff, 0x31, 0x9d], code, &[0x9c, 0x8f, 0x01, 0xdd, 0x36, 0xc3]]);
        unsafe {
            let f: extern "sysv64" fn(*const u8, *mut u8, *mut u8, *mut u64) = std::mem::transmute(self.0);
            f(from.as_ptr(), to.as_mut_ptr(), memory.as_mut_ptr(), flags);
        }
        to
    }

    /// Registers 0 and 1 of every file, with a memory operand at [RSI].
    pub fn vector(&self, code: &[u8], state: &mut Vectors) {
        self.write(&[
            // movaps xmm0,[rdi]; movaps xmm1,[rdi+16]; movq mm0,[rdi+32]; movq mm1,[rdi+40]
            &[0x0f, 0x28, 0x07, 0x0f, 0x28, 0x4f, 16, 0x0f, 0x6f, 0x47, 32, 0x0f, 0x6f, 0x4f, 40],
            // mov rax,[rdi+56]; mov rcx,[rdi+64]; push [rdi+72]; popfq; ldmxcsr [rdi+48]
            &[0x48, 0x8b, 0x47, 56, 0x48, 0x8b, 0x4f, 64, 0xff, 0x77, 72, 0x9d, 0x0f, 0xae, 0x57, 48],
            code,
            // stmxcsr [rdi+48]; ldmxcsr [rdi+52]; pushfq; pop [rdi+72]; mov [rdi+64],rcx; mov [rdi+56],rax
            &[0x0f, 0xae, 0x5f, 48, 0x0f, 0xae, 0x57, 52, 0x9c, 0x8f, 0x47, 72, 0x48, 0x89, 0x4f, 64, 0x48, 0x89, 0x47, 56],
            // movq [rdi+40],mm1; movq [rdi+32],mm0; movaps [rdi+16],xmm1; movaps [rdi],xmm0; emms; ret
            &[0x0f, 0x7f, 0x4f, 40, 0x0f, 0x7f, 0x47, 32, 0x0f, 0x29, 0x4f, 16, 0x0f, 0x29, 0x07, 0x0f, 0x77, 0xc3],
        ]);
        unsafe {
            let f: extern "sysv64" fn(*mut Vectors, *mut u8) = std::mem::transmute(self.0);
            let memory = (&raw mut (*state).memory).cast();
            f(state, memory);
        }
    }
}
