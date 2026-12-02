// src/hardware/soc/mod.rs
pub mod cpu;
pub mod memory;
pub mod perf;
pub mod system_bus;
pub mod systolic;
pub mod types;

use cpu::Cpu;
use memory::{DRAM_BASE, Dram};
use perf::{PERF_BASE, PERF_SIZE, PerfMonitor, PerfSnapshot};
use system_bus::{BusOwner, MmioEntry, SystemBus};
use systolic::{SYSTOLIC_BASE, SYSTOLIC_SIZE, SystolicArray};

use crate::hardware::IrqLines;

const INTERNAL_MMIO_RANGES: &[(u32, u32)] = &[
    (SYSTOLIC_BASE, SYSTOLIC_SIZE),
    (PERF_BASE, PERF_SIZE),
];

pub struct SoC {
    pub cpu: Cpu,
    pub dram: Dram,
    pub bus_owner: BusOwner,
    pub systolic: SystolicArray,
    pub perf: PerfMonitor,
    pub cycle: u64,
}

impl SoC {
    pub fn new(mem_size: usize) -> Self {
        Self {
            cpu: Cpu::new(),
            dram: Dram::new(mem_size),
            bus_owner: BusOwner::None,
            systolic: SystolicArray::new(),
            perf: PerfMonitor::new(),
            cycle: 0,
        }
    }

    pub fn is_internal_addr(&self, addr: u32, ram_size: u32) -> bool {
        Self::in_range(addr, DRAM_BASE, ram_size)
            || INTERNAL_MMIO_RANGES
                .iter()
                .any(|&(base, size)| Self::in_range(addr, base, size))
    }

    pub fn tick(&mut self, ext_mmio: &mut [MmioEntry<'_>], irqs: IrqLines) {
        self.cycle += 1;
        self.dram.tick();
        self.bus_owner = BusOwner::None;

        // 1. DMA 버스 마스터 실행 (Systolic Array 및 향후 통합 DMA)
        let dma_owner = self.step_dma();
        self.bus_owner = dma_owner;

        // 2. 인터럽트 핀 전달 및 CPU 1사이클 실행
        self.step_cpu(ext_mmio, irqs);

        // 3. 성능 카운터 1사이클 누적
        self.record_perf(dma_owner);
    }

    pub fn get_cycle(&self) -> u64 {
        self.cycle
    }

    // ========================================================================
    // 내부 스테이지 헬퍼
    // ========================================================================

    fn step_dma(&mut self) -> BusOwner {
        let mut dma_bus = SystemBus::new(self.bus_owner, &mut self.dram, &mut [], &mut []);
        self.systolic.tick(&mut dma_bus);
        dma_bus.owner
    }

    fn step_cpu(&mut self, ext_mmio: &mut [MmioEntry<'_>], irqs: IrqLines) {
        self.cpu
            .update_interrupt_pins(irqs.sw_irq, irqs.timer_irq, irqs.ext_irq);

        let mut int_mmio: [MmioEntry<'_>; 2] = [
            (SYSTOLIC_BASE, SYSTOLIC_SIZE, &mut self.systolic),
            (PERF_BASE, PERF_SIZE, &mut self.perf),
        ];

        let mut sys_bus = SystemBus::new(self.bus_owner, &mut self.dram, &mut int_mmio, ext_mmio);
        self.cpu.tick(&mut sys_bus);
        self.bus_owner = sys_bus.owner;
    }

    fn record_perf(&mut self, dma_owner: BusOwner) {
        let cycle_bus_owner = if dma_owner != BusOwner::None {
            dma_owner
        } else {
            self.bus_owner
        };

        let core = &self.cpu.core0;
        let active_pes = self.systolic.active_pe_count();
        self.perf.on_cycle(
            cycle_bus_owner,
            self.systolic.state,
            active_pes,
            PerfSnapshot {
                retired_insts: core.retired_insts,
                icache_hits: core.i_cache.hits,
                icache_misses: core.i_cache.misses,
                dcache_hits: core.d_cache.hits,
                dcache_misses: core.d_cache.misses,
            },
        );
    }

    #[inline]
    fn in_range(addr: u32, base: u32, size: u32) -> bool {
        addr.checked_sub(base).is_some_and(|offset| offset < size)
    }
}