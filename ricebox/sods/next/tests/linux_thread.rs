use sods_verifieder::execution::linux_thread::{Call, Outside, Thread, ThreadState, Tid};

#[test]
fn linux_register_widths_and_unsupported_services_are_exact() {
    let rax = 0x013579ab0000009e;
    let rdi = 0x2468acef00001002;
    assert_eq!(Call::from_registers(rax,rdi,0x001234567890),
        Ok(Call::SetFsBase { base: 0x001234567890 }));
    assert_eq!(Call::from_registers(0x013579ab000000da,u64::MAX,17),
        Ok(Call::SetTidAddress { address: u64::MAX }));
    assert_eq!(Call::from_registers(158,0x1003,17), Err(Outside::ArchOperation(0x1003)));
    assert_eq!(Call::from_registers(158,0xffffffff,17), Err(Outside::ArchOperation(-1)));
    assert_eq!(Call::from_registers(u64::MAX,0,0), Err(Outside::Syscall(-1)));
    assert_eq!(Call::from_registers(1,0,0), Err(Outside::Syscall(1)));
    assert!(Tid::new(0).is_none());
    assert!(Tid::new(0x80000000).is_none());
}

#[test]
fn tentative_updates_are_owner_local_and_discard_is_inert() {
    let mut a = Thread::new(Tid::new(17).unwrap());
    let mut b = Thread::new(Tid::new(42).unwrap());
    let before = a.state();
    let change = a.prepare(Call::SetFsBase { base: 0x401020 });
    assert_eq!(change.value(), 0);
    drop(change);
    assert_eq!(a.state(), before);

    let change_a = a.prepare(Call::SetFsBase { base: 0x401020 });
    let change_b = b.prepare(Call::SetTidAddress { address: u64::MAX });
    assert_eq!((change_a.value(),change_b.value()), (0,42));
    let receipt_a = change_a.acknowledge();
    let receipt_b = change_b.acknowledge();
    assert_eq!(receipt_a.state, ThreadState {fs_base:0x401020,clear_child_tid:0});
    assert_eq!(receipt_b.state, ThreadState {fs_base:0,clear_child_tid:u64::MAX});
    let denied = a.prepare(Call::SetFsBase { base: u64::MAX }).acknowledge();
    assert_eq!(denied.value, -1);
    assert_eq!(denied.state, receipt_a.state);
    let clear = b.prepare(Call::SetTidAddress { address: 0 }).acknowledge();
    assert_eq!(clear.value, 42);
    assert_eq!(clear.state, ThreadState::default());
    assert_eq!(a.prepare(Call::SetFsBase{base:0}).acknowledge().value,0);
    assert_eq!(a.state(),ThreadState::default());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_fs_and_clear_tid_abi_match_the_owner_service() {
    use std::{fs, path::PathBuf, process::Command};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    let dir = std::env::temp_dir().join(format!("sods-thread-abi-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let dir = Temp(dir);
    // This ELF is its own Linux process. No debugger, libc, signal wrapper,
    // substitution of guest registers or host FS changes in the test runner.
    fs::write(dir.0.join("entry.s"), r#"
.text
.global _start
_start:
    lea tls_word(%rip), %r12
    movabs $0x013579ab0000009e,%rax
    movabs $0x2468acef00001002,%rdi
    mov %r12,%rsi
    syscall
    mov %rax,result(%rip)
    mov %fs:0,%rax
    mov %rax,result+8(%rip)
    mov $158,%eax
    mov $0x1002,%edi
    mov $-1,%rsi
    syscall
    mov %rax,result+16(%rip)
    mov %fs:0,%rax
    mov %rax,result+24(%rip)
    mov $186,%eax
    syscall
    mov %rax,result+32(%rip)
    movabs $0x013579ab000000da,%rax
    lea tid_word(%rip),%rdi
    syscall
    mov %rax,result+40(%rip)
    mov tid_word(%rip),%eax
    mov %rax,result+48(%rip)
    mov $218,%eax
    mov $-1,%rdi
    syscall
    mov %rax,result+56(%rip)
    mov $218,%eax
    xor %edi,%edi
    syscall
    mov %rax,result+64(%rip)
    mov $1,%eax
    mov $1,%edi
    lea result(%rip),%rsi
    mov $72,%edx
    syscall
    mov $60,%eax
    mov $37,%edi
    syscall
.section .note.GNU-stack,"",@progbits
.data
tls_word: .quad 0x0123456789abcdef
tid_word: .long 0x12345678
.bss
.balign 8
result: .skip 72
    "#).unwrap();
    let command = |tool, args: &[&str]| {
        let out = Command::new(tool).current_dir(&dir.0).args(args).output().unwrap();
        assert!(out.status.success(), "{tool}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    command("as", &["--64","-o","entry.o","entry.s"]);
    command("ld", &["-m","elf_x86_64","-static","--build-id=none","-o","entry","entry.o"]);
    let labels = command("nm", &["-n","entry"]);
    let label = |name| {
        let [n,_,_] = labels.lines()
            .filter_map(|l| l.split_whitespace().collect::<Vec<_>>().try_into().ok())
            .find(|[_,_,id]: &[&str;3]| *id == name).unwrap();
        u64::from_str_radix(n,16).unwrap()
    };
    let native = Command::new(dir.0.join("entry")).output().unwrap();
    assert_eq!(native.status.code(),Some(37));
    assert!(native.stderr.is_empty());
    assert_eq!(native.stdout.len(),72);
    let words: Vec<_> = native.stdout.chunks_exact(8)
        .map(|word| u64::from_le_bytes(word.try_into().unwrap())).collect();
    let mut thread=Thread::new(Tid::new(u32::try_from(words[4]).unwrap()).unwrap());
    let base=label("tls_word");
    let tid_ptr=label("tid_word");
    let accepted = thread.prepare(Call::from_registers(0x013579ab0000009e,0x2468acef00001002,base).unwrap())
        .acknowledge();
    assert_eq!(accepted.value, words[0] as i64);
    assert_eq!(accepted.state.fs_base,base);
    assert_eq!(words[1],0x0123456789abcdef); // actual native %fs:0 load
    let invalid=thread.prepare(Call::SetFsBase {base:u64::MAX}).acknowledge();
    assert_eq!(invalid.value,words[2] as i64);
    assert_eq!(invalid.state.fs_base,base);
    assert_eq!(words[3],words[1]); // native failed change did not affect the live base
    let tid=thread.prepare(Call::from_registers(0x013579ab000000da,tid_ptr,0).unwrap()).acknowledge();
    assert_eq!(tid.value,words[5] as i64);
    assert_eq!(tid.state.clear_child_tid,tid_ptr);
    assert_eq!(words[6],0x12345678); // registering an address wrote nothing to it
    let arbitrary=thread.prepare(Call::SetTidAddress {address:u64::MAX}).acknowledge();
    assert_eq!(arbitrary.value,words[7] as i64);
    assert_eq!(arbitrary.state.clear_child_tid,u64::MAX);
    let disabled=thread.prepare(Call::SetTidAddress {address:0}).acknowledge();
    assert_eq!(disabled.value,words[8] as i64);
    assert_eq!(disabled.state.clear_child_tid,0);
    assert_eq!(words[4],words[5]);
    assert_eq!(words[4],words[7]);
    assert_eq!(words[4],words[8]);
}
