ENTRY(_start)
SECTIONS {
    . = 0x80000000;
    .text : { *(.text.entry) *(.text*) }
    . = ALIGN(4096);
    .data : { *(.data*) *(.sdata*) *(.rodata*) }
    .bss : { *(.bss*) *(.sbss*) }
}
