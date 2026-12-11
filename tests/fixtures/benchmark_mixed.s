.text
.globl _main
_main:
  sub sp, sp, #16
  stp x29, x30, [sp]
  movz w9, #50000
  movz w0, #7
1:
  bl helper
  sub x9, x9, #1
  cbz w9, 2f
  cbz wzr, 1b
2:
  ldp x29, x30, [sp]
  add sp, sp, #16
  ret

helper:
  sub sp, sp, #16
  str w0, [sp, #12]
  ldr w8, [sp, #12]
  cbz w8, 3f
  add w0, w8, #3
  add sp, sp, #16
  ret
3:
  movz w0, #1
  add sp, sp, #16
  ret
