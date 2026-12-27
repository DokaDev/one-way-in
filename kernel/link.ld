/* SPDX-License-Identifier: GPL-2.0-or-later */
/* One segment for each set of permissions and one for each stack, of the 16 the loader takes. It does
   not map what lies between two segments (boot-info.md, section 4), so a page left out below a stack
   is its guard page. The stacks of the programs lie at equal distances, for stacks.rs. */
ENTRY(_start)

PHDRS
{
    text PT_LOAD FLAGS(5);
    rodata PT_LOAD FLAGS(4);
    data PT_LOAD FLAGS(6);
    double_fault_stack PT_LOAD FLAGS(6);
    debug_stack PT_LOAD FLAGS(6);
    nmi_stack PT_LOAD FLAGS(6);
    main_stack PT_LOAD FLAGS(6);
    program_stack_0 PT_LOAD FLAGS(6);
    program_stack_1 PT_LOAD FLAGS(6);
    program_stack_2 PT_LOAD FLAGS(6);
    program_stack_3 PT_LOAD FLAGS(6);
}

SECTIONS
{
    . = 0xffffffff80000000;
    .text : { *(.text .text.*) } :text
    . = ALIGN(4096);
    .rodata : {
        *(.rodata .rodata.*)
        . = ALIGN(8);
        smap_places_start = .;
        KEEP(*(.smap_places))
        smap_places_end = .;
        ways_back_start = .;
        KEEP(*(.ways_back))
        ways_back_end = .;
    } :rodata
    . = ALIGN(4096);
    .data : { *(.data .data.*) *(.got .got.*) } :data
    .bss : { *(.bss .bss.*) } :data

    . = ALIGN(4096) + 4096;
    .double_fault_stack (NOLOAD) : { double_fault_stack_bottom = .; . += 16K; double_fault_stack_top = .; } :double_fault_stack
    . = ALIGN(4096) + 4096;
    .debug_stack (NOLOAD) : { debug_stack_bottom = .; . += 16K; debug_stack_top = .; } :debug_stack
    . = ALIGN(4096) + 4096;
    .nmi_stack (NOLOAD) : { nmi_stack_bottom = .; . += 16K; nmi_stack_top = .; } :nmi_stack
    . = ALIGN(4096) + 4096;
    .main_stack (NOLOAD) : { main_stack_bottom = .; . += 64K; main_stack_top = .; } :main_stack
    . = ALIGN(4096) + 4096;
    .program_stack_0 (NOLOAD) : { program_stacks_bottom = .; . += 16K; } :program_stack_0
    . = ALIGN(4096) + 4096;
    .program_stack_1 (NOLOAD) : { . += 16K; } :program_stack_1
    . = ALIGN(4096) + 4096;
    .program_stack_2 (NOLOAD) : { . += 16K; } :program_stack_2
    . = ALIGN(4096) + 4096;
    .program_stack_3 (NOLOAD) : { . += 16K; program_stacks_top = .; } :program_stack_3

    /DISCARD/ : { *(.eh_frame .eh_frame_hdr) }
}
