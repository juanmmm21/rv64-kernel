/* Los programas empiezan donde empieza la memoria de usuario. Cada zona ocupa sus propias páginas
   para que el núcleo pueda darle solo los permisos que le tocan. */
OUTPUT_ARCH(riscv)
ENTRY(_start)

SECTIONS
{
    . = 0x40000000;

    .text : { *(.text .text.*) }
    .rodata : ALIGN(4K) { *(.rodata .rodata.* .srodata .srodata.*) }
    /* Fuera de la sección: si no hay `.data`, la que empieza página es `.bss`. */
    . = ALIGN(4K);
    .data : { *(.data .data.* .sdata .sdata.*) }
    .bss : { *(.bss .bss.* .sbss .sbss.* COMMON) }

    /DISCARD/ : { *(.eh_frame .eh_frame.*) }
}
