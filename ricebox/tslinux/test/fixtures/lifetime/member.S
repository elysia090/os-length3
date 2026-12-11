.file "member.S"
.text
.global member
.type member,@function
member: mov $VALUE,%eax; ret
.section .note.GNU-stack,"",@progbits
