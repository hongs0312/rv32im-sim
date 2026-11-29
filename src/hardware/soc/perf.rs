use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

use crate::hardware::mmio_device::MmioDevice;
use crate::hardware::soc::system_bus::BusOwner;
use crate::hardware::soc::systolic::{ARRAY_SIZE, SystolicState};

pub const PERF_BASE: u32 = 0x4000_1000;
pub const PERF_SIZE: u32 = 0x100;

#[derive(Debug, Clone, Copy)]
enum PerfCmd {
    Start(u32),
    Stop,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PerfSnapshot {
    pub retired_insts: u64,
    pub icache_hits: u64,
    pub icache_misses: u64,
    pub dcache_hits: u64,
    pub dcache_misses: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RoiStats {
    pub roi_id: u32,
    pub cycles: u64,
    pub retired_insts: u64,

    pub icache_hits: u64,
    pub icache_misses: u64,
    pub dcache_hits: u64,
    pub dcache_misses: u64,

    pub bus_none: u64,
    pub bus_icache: u64,
    pub bus_dcache: u64,
    pub bus_systolic_dma: u64,
    pub bus_virtio_dma: u64,

    pub sys_loading: u64,
    pub sys_computing: u64,
    pub sys_storing: u64,
    pub active_pe_cycles: u64,
}

impl RoiStats {
    pub fn ipc(&self) -> f64 {
        if self.cycles == 0 {
            0.0
        } else {
            self.retired_insts as f64 / self.cycles as f64
        }
    }

    pub fn icache_hit_rate(&self) -> f64 {
        let total = self.icache_hits + self.icache_misses;
        if total == 0 {
            0.0
        } else {
            (self.icache_hits as f64 / total as f64) * 100.0
        }
    }

    pub fn dcache_hit_rate(&self) -> f64 {
        let total = self.dcache_hits + self.dcache_misses;
        if total == 0 {
            0.0
        } else {
            (self.dcache_hits as f64 / total as f64) * 100.0
        }
    }

    /// Computing 상태 동안 전체 PE(16x16=256개) 대비 평균 가동률(%)
    pub fn pe_utilization(&self) -> f64 {
        let max_pe_cycles = self.sys_computing * (ARRAY_SIZE * ARRAY_SIZE) as u64;
        if max_pe_cycles == 0 {
            0.0
        } else {
            (self.active_pe_cycles as f64 / max_pe_cycles as f64) * 100.0
        }
    }
}

pub struct PerfMonitor {
    active_roi: Option<RoiStats>,
    start_snap: PerfSnapshot,
    pending_cmd: Option<PerfCmd>,
    pub records: Vec<RoiStats>,
}

impl PerfMonitor {
    pub fn new() -> Self {
        Self {
            active_roi: None,
            start_snap: PerfSnapshot::default(),
            pending_cmd: None,
            records: Vec::new(),
        }
    }

    /// SoC::tick_with() 끝자락에서 매 사이클 호출
    pub fn on_cycle(
        &mut self,
        bus_owner: BusOwner,
        sys_state: SystolicState,
        active_pes: u64,
        snap: PerfSnapshot,
    ) {
        // 1. 이번 사이클에 들어온 MMIO Start/Stop 명령 반영
        if let Some(cmd) = self.pending_cmd.take() {
            match cmd {
                PerfCmd::Start(id) => {
                    self.start_snap = snap;
                    self.active_roi = Some(RoiStats {
                        roi_id: id,
                        ..Default::default()
                    });
                    return; // Start 명령을 쓴 사이클 자체는 카운트 제외
                }
                PerfCmd::Stop => {
                    if let Some(mut roi) = self.active_roi.take() {
                        roi.retired_insts = snap
                            .retired_insts
                            .saturating_sub(self.start_snap.retired_insts);
                        roi.icache_hits =
                            snap.icache_hits.saturating_sub(self.start_snap.icache_hits);
                        roi.icache_misses = snap
                            .icache_misses
                            .saturating_sub(self.start_snap.icache_misses);
                        roi.dcache_hits =
                            snap.dcache_hits.saturating_sub(self.start_snap.dcache_hits);
                        roi.dcache_misses = snap
                            .dcache_misses
                            .saturating_sub(self.start_snap.dcache_misses);
                        self.records.push(roi);
                    }
                    return;
                }
            }
        }

        // 2. ROI 활성 중일 때만 단순 정수 카운터 누적
        let Some(roi) = self.active_roi.as_mut() else {
            return;
        };

        roi.cycles += 1;

        match bus_owner {
            BusOwner::None => roi.bus_none += 1,
            BusOwner::ICache => roi.bus_icache += 1,
            BusOwner::DCache => roi.bus_dcache += 1,
            BusOwner::SystolicDma => roi.bus_systolic_dma += 1,
            BusOwner::VirtioDma => roi.bus_virtio_dma += 1,
        }

        match sys_state {
            SystolicState::LoadingA | SystolicState::LoadingB => roi.sys_loading += 1,
            SystolicState::Computing => {
                roi.sys_computing += 1;
                roi.active_pe_cycles += active_pes;
            }
            SystolicState::Storing => roi.sys_storing += 1,
            SystolicState::Idle | SystolicState::Done => {}
        }
    }

    pub fn print_summary(&self) {
        if self.records.is_empty() {
            return;
        }
        println!("\n{:=^88}", " ROI Performance Summary ");
        println!(
            "{:<6} {:>10} {:>6} {:>9} {:>9} {:>10} {:>10} {:>10} {:>8}",
            "ROI",
            "Cycles",
            "IPC",
            "I$ Hit%",
            "D$ Hit%",
            "Bus(CPU)",
            "Bus(DMA)",
            "Sys(Comp)",
            "PE Util%"
        );
        for r in &self.records {
            println!(
                "{:<6} {:>10} {:>6.3} {:>8.2}% {:>8.2}% {:>10} {:>10} {:>10} {:>7.2}%",
                r.roi_id,
                r.cycles,
                r.ipc(),
                r.icache_hit_rate(),
                r.dcache_hit_rate(),
                r.bus_icache + r.bus_dcache,
                r.bus_systolic_dma,
                r.sys_computing,
                r.pe_utilization()
            );
        }
        println!("{:=^88}", "");
    }

    pub fn write_csv(&self, path: &Path) -> io::Result<()> {
        let mut f = File::create(path)?;
        writeln!(
            f,
            "roi_id,cycles,retired_insts,ipc,icache_hits,icache_misses,icache_hit_rate,dcache_hits,dcache_misses,dcache_hit_rate,bus_none,bus_icache,bus_dcache,bus_systolic_dma,bus_virtio_dma,sys_loading,sys_computing,sys_storing,active_pe_cycles,pe_utilization"
        )?;
        for r in &self.records {
            writeln!(
                f,
                "{},{},{},{:.4},{},{},{:.2},{},{},{:.2},{},{},{},{},{},{},{},{},{},{:.2}",
                r.roi_id,
                r.cycles,
                r.retired_insts,
                r.ipc(),
                r.icache_hits,
                r.icache_misses,
                r.icache_hit_rate(),
                r.dcache_hits,
                r.dcache_misses,
                r.dcache_hit_rate(),
                r.bus_none,
                r.bus_icache,
                r.bus_dcache,
                r.bus_systolic_dma,
                r.bus_virtio_dma,
                r.sys_loading,
                r.sys_computing,
                r.sys_storing,
                r.active_pe_cycles,
                r.pe_utilization()
            )?;
        }
        Ok(())
    }
}

impl Default for PerfMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl MmioDevice for PerfMonitor {
    fn read(&mut self, offset: u32) -> Result<u32, String> {
        match offset {
            0x00 => Ok(self.active_roi.map_or(0, |r| r.roi_id)),
            _ => Err(format!("PerfMonitor: invalid read offset 0x{:X}", offset)),
        }
    }

    fn write(&mut self, offset: u32, value: u32) -> Result<(), String> {
        match offset {
            0x00 => {
                self.pending_cmd = if value == 0 {
                    Some(PerfCmd::Stop)
                } else {
                    Some(PerfCmd::Start(value))
                };
                Ok(())
            }
            _ => Err(format!("PerfMonitor: invalid write offset 0x{:X}", offset)),
        }
    }
}
