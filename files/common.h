#ifndef COMMON_H
#define COMMON_H

// 시스톨릭 어레이 하드웨어 타일 크기
#define TILE 16

// 가속기 및 캐시 제어용 MMIO (OS 디바이스 드라이버 영역)
#define SYSTOLIC_STATUS   (*(volatile unsigned int *)0x40000000)
#define SYSTOLIC_ADDR_A   (*(volatile unsigned int *)0x40000004)
#define SYSTOLIC_ADDR_B   (*(volatile unsigned int *)0x40000008)
#define SYSTOLIC_ADDR_C   (*(volatile unsigned int *)0x4000000C)
#define SYSTOLIC_START    (*(volatile unsigned int *)0x40000010)
#define SYSTOLIC_STRIDE_A (*(volatile unsigned int *)0x40000014)
#define SYSTOLIC_STRIDE_B (*(volatile unsigned int *)0x40000018)
#define SYSTOLIC_STRIDE_C (*(volatile unsigned int *)0x4000001C)

#define HW_TIMER     (*(volatile unsigned int *)0x40000020)
#define DCACHE_FLUSH (*(volatile unsigned int *)0x40000030)
#define PERF_CTRL    (*(volatile unsigned int *)0x40001000)

// Systolic Array 제어 플래그
#define SYSTOLIC_CTRL_START      (1U << 0)
#define SYSTOLIC_CTRL_ACCUMULATE (1U << 1)
#define SYSTOLIC_CTRL_SKIP_STORE (1U << 2)

// PerfMonitor ROI 식별자 (0은 Stop 예약)
#define ROI_SYSTOLIC 1
#define ROI_CPU      2

// SBI 확장 서비스 번호 (RISC-V Legacy SBI 규격 기반)
#define SBI_SET_TIMER       0
#define SBI_CONSOLE_PUTCHAR 1
#define SBI_SHUTDOWN        8
#define SBI_REGISTER_IRQ    9 // OS 타이머 콜백 등록용 커스텀 SBI

extern volatile int timer_interrupt_fired;

// ============================================================================
// Inline 헬퍼 (SBI 호출, 성능 카운터, 메모리 배리어)
// ============================================================================
static inline int sbi_call(int which, unsigned int arg0, unsigned int arg1, unsigned int arg2) {
    register unsigned int a0 asm("a0") = arg0;
    register unsigned int a1 asm("a1") = arg1;
    register unsigned int a2 asm("a2") = arg2;
    register unsigned int a7 asm("a7") = which;
    asm volatile("ecall"
                 : "+r"(a0)
                 : "r"(a1), "r"(a2), "r"(a7)
                 : "memory");
    return a0;
}

static inline void perf_start(unsigned int roi_id) {
    __asm__ __volatile__("" ::: "memory");
    PERF_CTRL = roi_id;
    __asm__ __volatile__("" ::: "memory");
}

static inline void perf_stop(void) {
    __asm__ __volatile__("" ::: "memory");
    PERF_CTRL = 0;
    __asm__ __volatile__("" ::: "memory");
}

static inline void mem_fence(void) {
    __asm__ __volatile__("fence" ::: "memory");
}

// ============================================================================
// SBI / 표준 입출력 / Systolic 드라이버 API
// ============================================================================
void sbi_putchar(char c);
void sbi_register_irq_handler(void (*handler)(void));
void sbi_shutdown(int exit_code);

void k_putchar(char c);
void k_printf(const char *fmt, ...);

void matmul_systolic(unsigned int *mat_a, unsigned int *mat_b, unsigned int *mat_c);
void matmul_systolic_tiled(unsigned int *mat_a, unsigned int *mat_b, unsigned int *mat_c,
                           int m, int k_dim, int n);

#endif // COMMON_H