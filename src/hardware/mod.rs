// src/hardware/mod.rs
pub mod clint;
pub mod clocked;
pub mod dma;
pub mod mmio_device;
pub mod soc;
pub mod syscon;
pub mod uart;
pub mod units;
pub mod virtio_blk;

use clint::{CLINT_BASE, CLINT_SIZE, Clint};
use soc::SoC;
use soc::system_bus::MmioEntry;
use syscon::{SYSCON_BASE, SYSCON_SIZE, Syscon};
use uart::{UART_BASE, UART_SIZE, Uart};
use virtio_blk::{VIRTIO_BASE, VIRTIO_SIZE, VirtioBlk};

const EXTERNAL_MMIO_RANGES: &[(u32, u32)] = &[
    (CLINT_BASE, CLINT_SIZE),
    (UART_BASE, UART_SIZE),
    (SYSCON_BASE, SYSCON_SIZE),
    (VIRTIO_BASE, VIRTIO_SIZE),
];

/// 보드(외부 장치)에서 SoC 핀으로 들어가는 인터럽트 신호
#[derive(Clone, Copy, Default)]
pub struct IrqLines {
    pub sw_irq: bool,
    pub timer_irq: bool,
    pub ext_irq: bool,
}

pub struct Board {
    pub soc: SoC,
    pub clint: Clint,
    pub uart: Uart,
    pub syscon: Syscon,
    pub virtio_blk: VirtioBlk,
}

impl Board {
    pub fn new(mem_size: usize, disk_path: &str) -> Self {
        Self {
            soc: SoC::new(mem_size),
            clint: Clint::new(),
            uart: Uart::new(),
            syscon: Syscon::new(),
            virtio_blk: VirtioBlk::new(disk_path),
        }
    }

    pub fn is_valid_mem_addr(&self, addr: u32, ram_size: u32) -> bool {
        self.soc.is_internal_addr(addr, ram_size)
            || EXTERNAL_MMIO_RANGES
                .iter()
                .any(|&(base, size)| addr.checked_sub(base).is_some_and(|off| off < size))
    }

    pub fn pc(&self) -> u32 {
        self.soc.cpu.core0.pc
    }

    /// 계층 1: Board -> SoC 틱 전파
    pub fn tick(&mut self) {
        // 1. 외부 장치 진행 및 인터럽트 핀 수집
        let (sw_irq, timer_irq) = self.clint.tick();
        self.virtio_blk.process_sync_dma(&mut self.soc.dram);

        let irqs = IrqLines {
            sw_irq,
            timer_irq,
            ext_irq: self.virtio_blk.is_interrupting(),
        };

        // 2. 외부 MMIO 버스 매핑 구성
        let mut ext_mmio: [MmioEntry<'_>; 4] = [
            (CLINT_BASE, CLINT_SIZE, &mut self.clint),
            (UART_BASE, UART_SIZE, &mut self.uart),
            (SYSCON_BASE, SYSCON_SIZE, &mut self.syscon),
            (VIRTIO_BASE, VIRTIO_SIZE, &mut self.virtio_blk),
        ];

        // 3. SoC 1사이클 진행
        self.soc.tick(&mut ext_mmio, irqs);
    }
}
