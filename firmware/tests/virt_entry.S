/* RISC-V virt, single hart. Enable FPU, then report completion over UART. */
.section .text.entry
.globl _start
_start:
    li sp, 0x81000000
    li t0, 0x6000
    csrs mstatus, t0
    call main
    bnez a0, 1f
    li t0, 0x10000000
    li t1, 33
    sb t1, 0(t0)
1:  j 1b
