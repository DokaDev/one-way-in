/* SPDX-License-Identifier: GPL-2.0-or-later */
/* One segment for each set of permissions, with a page between them that is never mapped. The kernel
   puts the shared page and the stack behind them, at the addresses in src/agreed.rs. The area for
   buffers ends where the data ends, which is where the kernel looks for it. */
ENTRY(_start)

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
}

SECTIONS
{
    . = 0x400000;
    .text : { *(.text .text.*) } :text
    . = ALIGN(4096) + 4096;
    .rodata : { *(.rodata .rodata.*) } :rodata
    . = ALIGN(4096) + 4096;
    .data : { *(.data .data.*) *(.got .got.*) } :data
    .bss : {
        *(.bss .bss.*)
        . = ALIGN(4096);
        *(.area)
    } :data

    /DISCARD/ : { *(.eh_frame .eh_frame_hdr .comment) }
}
