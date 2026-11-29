// #include "common.h"

// #define MAX_DIM 64

// static unsigned int A[MAX_DIM * MAX_DIM] __attribute__((aligned(16)));
// static unsigned int B[MAX_DIM * MAX_DIM] __attribute__((aligned(16)));
// static unsigned int C_cpu[MAX_DIM * MAX_DIM] __attribute__((aligned(16)));
// static unsigned int C_sys[MAX_DIM * MAX_DIM] __attribute__((aligned(16)));

// void matmul_cpu(unsigned int *mat_a, unsigned int *mat_b, unsigned int *mat_c,
//                 int m, int k_dim, int n) {
//     for (int i = 0; i < m; i++) {
//         for (int j = 0; j < n; j++) {
//             unsigned int sum = 0;
//             for (int k = 0; k < k_dim; k++) {
//                 sum += mat_a[i * k_dim + k] * mat_b[k * n + j];
//             }
//             mat_c[i * n + j] = sum;
//         }
//     }
// }

// int main(void) {
//     k_printf("\n=========================== RISC-V Booting ===========================\n");
//     k_printf("Standard I/O via SBI ecall is working perfectly!\n\n");
//     k_printf("\nStarting RISC-V SoC Benchmark...\n");

//     for (int i = 0; i < N * N; i++) {
//         A[i] = i % 10;
//         B[i] = (i + 1) % 10;
//     }

//     unsigned int start_time, end_time;
//     unsigned int cpu_cycles, sys_cycles;

//     mem_fence();

//     // ROI #1: Systolic Array
//     unsigned int sys_start_time = HW_TIMER;
//     start_time = HW_TIMER;
//     perf_start(ROI_SYSTOLIC);
//     matmul_systolic_tiled(A, B, C_sys, N, N, N);
//     perf_stop();
//     end_time = HW_TIMER;
//     sys_cycles = end_time - start_time;

//     mem_fence();

//     // ROI #2: CPU
//     start_time = HW_TIMER;
//     perf_start(ROI_CPU);
//     matmul_cpu(A, B, C_cpu, N, N, N);
//     perf_stop();
//     end_time = HW_TIMER;
//     cpu_cycles = end_time - start_time;

//     unsigned int has_error = 0;
//     for (int i = 0; i < N * N; i++) {
//         if (C_cpu[i] != C_sys[i]) {
//             has_error = 1;
//             break;
//         }
//     }

//     k_printf("======================== RISC-V SoC Benchmark ========================\n");
//     k_printf("SYS Start  : %u cycle\n", sys_start_time);
//     k_printf("CPU Cycles : %u cycles\n", cpu_cycles);
//     k_printf("SYS Cycles : %u cycles\n", sys_cycles);
//     k_printf("Speedup    : %u times Approx. Fast!\n", sys_cycles ? (cpu_cycles / sys_cycles) : 0);

//     if (has_error != 0) {
//         k_printf("\n[ERROR] OS Kernel Halt Reason: has_error = %d\n", has_error);
//     } else {
//         k_printf("\n[SUCCESS] All tests passed!\n");
//     }

//     sbi_shutdown(has_error);
//     return has_error;
// }

#include "common.h"

#define MAX_DIM 64

static unsigned int A[MAX_DIM * MAX_DIM] __attribute__((aligned(16)));
static unsigned int B[MAX_DIM * MAX_DIM] __attribute__((aligned(16)));
static unsigned int C_cpu[MAX_DIM * MAX_DIM] __attribute__((aligned(16)));
static unsigned int C_sys[MAX_DIM * MAX_DIM] __attribute__((aligned(16)));

void matmul_cpu(unsigned int *mat_a, unsigned int *mat_b, unsigned int *mat_c,
                int m, int k_dim, int n) {
    for (int i = 0; i < m; i++) {
        for (int j = 0; j < n; j++) {
            unsigned int sum = 0;
            for (int k = 0; k < k_dim; k++) {
                sum += mat_a[i * k_dim + k] * mat_b[k * n + j];
            }
            mat_c[i * n + j] = sum;
        }
    }
}

static unsigned int run_case(int m, int k_dim, int n,
                             unsigned int roi_sys, unsigned int roi_cpu) {
    for (int i = 0; i < m * k_dim; i++) {
        A[i] = (i * 3 + 1) % 10;
    }
    for (int i = 0; i < k_dim * n; i++) {
        B[i] = (i * 7 + 2) % 10;
    }
    // 이전 테스트 잔여 데이터로 인한 오탐 방지용 센티널 초기화
    for (int i = 0; i < m * n; i++) {
        C_cpu[i] = 0xDEADBEEF;
        C_sys[i] = 0xCAFEBABE;
    }

    mem_fence();

    unsigned int t0 = HW_TIMER;
    perf_start(roi_sys);
    matmul_systolic_tiled(A, B, C_sys, m, k_dim, n);
    perf_stop();
    unsigned int sys_cycles = HW_TIMER - t0;

    mem_fence();

    t0 = HW_TIMER;
    perf_start(roi_cpu);
    matmul_cpu(A, B, C_cpu, m, k_dim, n);
    perf_stop();
    unsigned int cpu_cycles = HW_TIMER - t0;

    unsigned int err = 0;
    for (int i = 0; i < m * n; i++) {
        if (C_cpu[i] != C_sys[i]) {
            k_printf("  [MISMATCH] idx=%u cpu=%u sys=%u\n", i, C_cpu[i], C_sys[i]);
            err = 1;
            break;
        }
    }

    k_printf("[%ux%ux%u] CPU: %u | SYS: %u | Speedup: %ux | %s\n",
             m, k_dim, n, cpu_cycles, sys_cycles,
             sys_cycles ? (cpu_cycles / sys_cycles) : 0,
             err ? "FAIL" : "PASS");

    return err;
}

int main(void) {
    k_printf("\n=========================== RISC-V Booting ===========================\n");
    k_printf("Running Arbitrary-Size Tiled Matmul Verification...\n\n");

    unsigned int has_error = 0;
    has_error |= run_case(7, 5, 9, 1, 2);
    has_error |= run_case(20, 20, 20, 3, 4);
    has_error |= run_case(35, 23, 19, 5, 6);
    has_error |= run_case(64, 64, 64, 7, 8);

    if (has_error != 0) {
        k_printf("\n[ERROR] Some test cases failed!\n");
    } else {
        k_printf("\n[SUCCESS] All arbitrary-size matmul tests passed!\n");
    }

    sbi_shutdown(has_error);
    return has_error;
}