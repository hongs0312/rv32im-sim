#include "common.h"
#include <stdarg.h>
#include <stddef.h>

volatile int timer_interrupt_fired = 0;

void *memset(void *s, int c, size_t n) {
    volatile unsigned char *p = (volatile unsigned char *)s;
    while (n--) {
        *p++ = (unsigned char)c;
    }
    return s;
}

void *memcpy(void *dst, const void *src, size_t n) {
    unsigned char *d = (unsigned char *)dst;
    const unsigned char *s = (const unsigned char *)src;
    while (n--) {
        *d++ = *s++;
    }
    return dst;
}

// ============================================================================
// 1. SBI 시스템 콜 래퍼
// ============================================================================
void sbi_putchar(char c) {
    sbi_call(SBI_CONSOLE_PUTCHAR, (unsigned int)c, 0, 0);
}

void sbi_register_irq_handler(void (*handler)(void)) {
    sbi_call(SBI_REGISTER_IRQ, (unsigned int)handler, 0, 0);
}

void sbi_shutdown(int exit_code) {
    sbi_call(SBI_SHUTDOWN, (unsigned int)exit_code, 0, 0);
    while (1) {
    }
}

// ============================================================================
// 2. 표준 입출력 (Standard I/O) 계층
// ============================================================================
void k_putchar(char c) {
    if (c == '\n') {
        sbi_putchar('\r');
    }
    sbi_putchar(c);
}

static void print_int(unsigned int num) {
    char buf[16];
    int i = 0;
    if (num == 0) {
        k_putchar('0');
        return;
    }
    while (num > 0) {
        buf[i++] = (num % 10) + '0';
        num /= 10;
    }
    while (i > 0) {
        k_putchar(buf[--i]);
    }
}

void k_printf(const char *fmt, ...) {
    va_list args;
    va_start(args, fmt);

    while (*fmt != '\0') {
        if (*fmt == '%') {
            fmt++;
            if (*fmt == 'd' || *fmt == 'u') {
                unsigned int val = va_arg(args, unsigned int);
                print_int(val);
            } else if (*fmt == 's') {
                char *s = va_arg(args, char *);
                while (*s) {
                    k_putchar(*s++);
                }
            } else if (*fmt == 'c') {
                char c = (char)va_arg(args, int);
                k_putchar(c);
            }
        } else {
            k_putchar(*fmt);
        }
        fmt++;
    }

    va_end(args);
}

// ============================================================================
// 3. Systolic Array 디바이스 드라이버
// ============================================================================
static unsigned int pack_a[TILE * TILE] __attribute__((aligned(16)));
static unsigned int pack_b[TILE * TILE] __attribute__((aligned(16)));
static unsigned int pack_c[TILE * TILE] __attribute__((aligned(16)));

static void pack_tile(unsigned int *dst, const unsigned int *src,
                      int stride_elems, int rows, int cols) {
    for (int r = 0; r < TILE; r++) {
        unsigned int *dst_row = &dst[r * TILE];
        if (r < rows) {
            const unsigned int *src_row = &src[r * stride_elems];
            for (int c = 0; c < cols; c++) {
                dst_row[c] = src_row[c];
            }
            for (int c = cols; c < TILE; c++) {
                dst_row[c] = 0;
            }
        } else {
            for (int c = 0; c < TILE; c++) {
                dst_row[c] = 0;
            }
        }
    }
}

static void unpack_tile(unsigned int *dst, const unsigned int *src,
                        int stride_elems, int rows, int cols) {
    for (int r = 0; r < rows; r++) {
        unsigned int *dst_row = &dst[r * stride_elems];
        const unsigned int *src_row = &src[r * TILE];
        for (int c = 0; c < cols; c++) {
            dst_row[c] = src_row[c];
        }
    }
}

void matmul_systolic(unsigned int *mat_a, unsigned int *mat_b, unsigned int *mat_c) {
    SYSTOLIC_STRIDE_A = TILE * sizeof(unsigned int);
    SYSTOLIC_STRIDE_B = TILE * sizeof(unsigned int);
    SYSTOLIC_STRIDE_C = TILE * sizeof(unsigned int);
    SYSTOLIC_ADDR_A = (unsigned int)mat_a;
    SYSTOLIC_ADDR_B = (unsigned int)mat_b;
    SYSTOLIC_ADDR_C = (unsigned int)mat_c;
    SYSTOLIC_START = SYSTOLIC_CTRL_START;
    while (SYSTOLIC_STATUS != 2) {
    }
}

void matmul_systolic_tiled(unsigned int *mat_a, unsigned int *mat_b, unsigned int *mat_c,
                           int m, int k_dim, int n) {
    if (m <= 0 || k_dim <= 0 || n <= 0) {
        return;
    }

    const unsigned int tile_stride = TILE * sizeof(unsigned int);
    const unsigned int a_stride = (unsigned int)(k_dim * sizeof(unsigned int));
    const unsigned int b_stride = (unsigned int)(n * sizeof(unsigned int));
    const unsigned int c_stride = (unsigned int)(n * sizeof(unsigned int));

    const int a_stride_aligned = ((k_dim & 3) == 0);
    const int b_stride_aligned = ((n & 3) == 0);
    const int c_stride_aligned = ((n & 3) == 0);

    for (int i = 0; i < m; i += TILE) {
        int mh = (m - i < TILE) ? (m - i) : TILE;

        for (int j = 0; j < n; j += TILE) {
            int nw = (n - j < TILE) ? (n - j) : TILE;

            unsigned int *c_ptr = &mat_c[i * n + j];
            int fast_c = (mh == TILE) && (nw == TILE) &&
                         c_stride_aligned && (((unsigned int)c_ptr & 0xF) == 0);

            if (fast_c) {
                SYSTOLIC_ADDR_C = (unsigned int)c_ptr;
                SYSTOLIC_STRIDE_C = c_stride;
            } else {
                SYSTOLIC_ADDR_C = (unsigned int)pack_c;
                SYSTOLIC_STRIDE_C = tile_stride;
            }

            for (int k = 0; k < k_dim; k += TILE) {
                int kh = (k_dim - k < TILE) ? (k_dim - k) : TILE;

                unsigned int *a_ptr = &mat_a[i * k_dim + k];
                unsigned int *b_ptr = &mat_b[k * n + j];

                int fast_a = (mh == TILE) && (kh == TILE) &&
                             a_stride_aligned && (((unsigned int)a_ptr & 0xF) == 0);
                int fast_b = (kh == TILE) && (nw == TILE) &&
                             b_stride_aligned && (((unsigned int)b_ptr & 0xF) == 0);

                int need_fence = 0;

                if (fast_a) {
                    SYSTOLIC_ADDR_A = (unsigned int)a_ptr;
                    SYSTOLIC_STRIDE_A = a_stride;
                } else {
                    pack_tile(pack_a, a_ptr, k_dim, mh, kh);
                    SYSTOLIC_ADDR_A = (unsigned int)pack_a;
                    SYSTOLIC_STRIDE_A = tile_stride;
                    need_fence = 1;
                }

                if (fast_b) {
                    SYSTOLIC_ADDR_B = (unsigned int)b_ptr;
                    SYSTOLIC_STRIDE_B = b_stride;
                } else {
                    pack_tile(pack_b, b_ptr, n, kh, nw);
                    SYSTOLIC_ADDR_B = (unsigned int)pack_b;
                    SYSTOLIC_STRIDE_B = tile_stride;
                    need_fence = 1;
                }

                if (need_fence) {
                    mem_fence();
                }

                unsigned int ctrl = SYSTOLIC_CTRL_START;
                if (k > 0) {
                    ctrl |= SYSTOLIC_CTRL_ACCUMULATE;
                }
                if (k + TILE < k_dim) {
                    ctrl |= SYSTOLIC_CTRL_SKIP_STORE;
                }

                SYSTOLIC_START = ctrl;
                while (SYSTOLIC_STATUS != 2) {
                }
            }

            if (!fast_c) {
                mem_fence();
                unpack_tile(c_ptr, pack_c, n, mh, nw);
            }
        }
    }
}