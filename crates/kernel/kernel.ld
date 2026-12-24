/* La máquina empieza a ejecutar en el primer byte de la RAM: ahí va `_start`. Cada zona empieza en
   su propia página para poder darle después sus propios permisos. */
OUTPUT_ARCH(riscv)
ENTRY(_start)

/* Una conexión de red mide 17K, y se monta aquí antes de llevarla a su sitio. */
STACK_SIZE = 128K;

SECTIONS
{
    . = 0x80000000;

    .text : {
        KEEP(*(.text.start))
        *(.text .text.*)
        . = ALIGN(4K);
    }
    __text_end = .;

    .rodata : {
        *(.rodata .rodata.* .srodata .srodata.*)
        . = ALIGN(4K);
    }
    __rodata_end = .;

    .data : {
        *(.data .data.* .sdata .sdata.*)
        . = ALIGN(8);
    }

    .bss (NOLOAD) : {
        __bss_start = .;
        *(.bss .bss.* .sbss .sbss.* COMMON)
        . = ALIGN(8);
        __bss_end = .;
    }

    /* Página que se queda sin mapear, para cazar una pila que se desborda. */
    .guard (NOLOAD) : ALIGN(4K) {
        __stack_guard = .;
        . += 4K;
    }

    .stack (NOLOAD) : ALIGN(4K) {
        . += STACK_SIZE;
        __stack_top = .;
    }
    __kernel_end = .;

    /DISCARD/ : { *(.eh_frame .eh_frame.*) }
}
