pub mod mmio;
pub mod processing_element;
pub mod scratchpad;

use crate::hardware::clocked::Clocked;
use crate::hardware::dma::{BlockDma, DmaCollect, DmaCommand, DmaInputs, DmaIssue};
use crate::hardware::soc::system_bus::{BusOwner, SystemBus};
use crate::hardware::soc::types::OpStatus;

use processing_element::{MAC_LATENCY, PeInputs, ProcessingElement};
use scratchpad::Scratchpad;

pub const ARRAY_SIZE: usize = 16;
pub const INNER_DIM: usize = 16;

pub const CTRL_START: u32 = 1 << 0;
pub const CTRL_ACCUMULATE: u32 = 1 << 1;
pub const CTRL_SKIP_STORE: u32 = 1 << 2;

// Systolic Array의 DMA 전송 블록 수 계산 (16바이트 = u32 4개 단위)
const A_BLOCKS: usize = (ARRAY_SIZE * INNER_DIM) / 4;
const B_BLOCKS: usize = (INNER_DIM * ARRAY_SIZE) / 4;
const C_BLOCKS: usize = (ARRAY_SIZE * ARRAY_SIZE) / 4;

const ROW_BLOCKS: usize = ARRAY_SIZE / 4; // 16원소 = 64B = 4블록

pub const SYSTOLIC_BASE: u32 = 0x4000_0000;
pub const SYSTOLIC_SIZE: u32 = 0x1000; // 4KB

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct StreamValue {
    pub value: u32,
    pub valid: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SystolicState {
    Idle,
    LoadingA,
    LoadingB,
    Computing,
    Storing,
    Done,
}

pub struct SystolicArray {
    pub status: u32,
    pub addr_a: u32,
    pub addr_b: u32,
    pub addr_c: u32,
    pub stride_a: u32,
    pub stride_b: u32,
    pub stride_c: u32,
    pub store_c: bool,
    pub state: SystolicState,

    pub dma: BlockDma,
    pub scratchpad: Scratchpad,
    pub pes: [[ProcessingElement; ARRAY_SIZE]; ARRAY_SIZE],

    pub cycle: usize,
    pub global_time: u32,
}

impl SystolicArray {
    pub fn new() -> Self {
        Self {
            status: 0,
            addr_a: 0,
            addr_b: 0,
            addr_c: 0,
            stride_a: (INNER_DIM * 4) as u32,
            stride_b: (ARRAY_SIZE * 4) as u32,
            stride_c: (ARRAY_SIZE * 4) as u32,
            store_c: true,
            state: SystolicState::Idle,

            dma: BlockDma::new(),
            scratchpad: Scratchpad::new(),
            pes: [[ProcessingElement::new(); ARRAY_SIZE]; ARRAY_SIZE],

            cycle: 0,
            global_time: 0,
        }
    }

    /// 기존 단일 16x16 호출 호환용
    pub fn start(&mut self, addr_a: u32, addr_b: u32, addr_c: u32) {
        self.addr_a = addr_a;
        self.addr_b = addr_b;
        self.addr_c = addr_c;
        self.start_with_ctrl(CTRL_START);
    }

    pub fn start_with_ctrl(&mut self, ctrl: u32) {
        let accumulate = (ctrl & CTRL_ACCUMULATE) != 0;
        self.store_c = (ctrl & CTRL_SKIP_STORE) == 0;
        self.status = 1;

        self.scratchpad.clear();
        for row in 0..ARRAY_SIZE {
            for col in 0..ARRAY_SIZE {
                if accumulate {
                    self.pes[row][col].reset_pipeline();
                } else {
                    self.pes[row][col].clear();
                }
            }
        }

        self.dma = BlockDma::new();
        self.state = SystolicState::LoadingA;
    }

    pub fn step(&mut self, bus: &mut SystemBus) {
        self.global_time = self.global_time.wrapping_add(1);

        match self.state {
            SystolicState::Idle | SystolicState::Done => {}

            SystolicState::LoadingA => {
                if self.step_dma_read(bus, self.addr_a, A_BLOCKS, true) {
                    self.state = SystolicState::LoadingB;
                }
            }

            SystolicState::LoadingB => {
                if self.step_dma_read(bus, self.addr_b, B_BLOCKS, false) {
                    self.cycle = 0;
                    self.state = SystolicState::Computing;
                }
            }

            SystolicState::Computing => {
                // Phase 1: Evaluate (모든 PE가 현재 클럭 레지스터만 불변 참조)
                let mut next_pes = [[ProcessingElement::new(); ARRAY_SIZE]; ARRAY_SIZE];

                for row in 0..ARRAY_SIZE {
                    for col in 0..ARRAY_SIZE {
                        let a_in = if col == 0 {
                            self.scratchpad.a_input(row, self.cycle)
                        } else {
                            self.pes[row][col - 1].a_reg
                        };

                        let b_in = if row == 0 {
                            self.scratchpad.b_input(col, self.cycle)
                        } else {
                            self.pes[row - 1][col].b_reg
                        };

                        let (_, next_pe) = self.pes[row][col].evaluate(&PeInputs {
                            a_in,
                            b_in,
                            clear: false,
                        });
                        next_pes[row][col] = next_pe;
                    }
                }

                // Phase 2: Commit (클럭 엣지에서 일괄 갱신)
                for row in 0..ARRAY_SIZE {
                    for col in 0..ARRAY_SIZE {
                        self.pes[row][col].commit(next_pes[row][col]);
                    }
                }

                self.cycle += 1;

                let total_cycles = (ARRAY_SIZE * 2 - 2) + (INNER_DIM - 1) + MAC_LATENCY;
                if self.cycle >= total_cycles {
                    if self.store_c {
                        self.state = SystolicState::Storing;
                    } else {
                        self.state = SystolicState::Done;
                        self.status = 2;
                    }
                }
            }

            SystolicState::Storing => {
                if self.step_dma_store(bus) {
                    self.state = SystolicState::Done;
                    self.status = 2;
                }
            }
        }
    }

    fn step_dma_read(
        &mut self,
        bus: &mut SystemBus,
        base_addr: u32,
        block_count: usize,
        is_a: bool,
    ) -> bool {
        let stride_bytes = if is_a {
            self.stride_a as usize
        } else {
            self.stride_b as usize
        };
        let start = if self.dma.is_ready_for_start() {
            Some(DmaCommand::Read {
                base_addr,
                block_count,
                row_blocks: ROW_BLOCKS,
                stride_bytes,
            })
        } else {
            None
        };

        let collect_data = match self.dma.collect_req() {
            Some(DmaCollect::Read { addr, .. }) => {
                match bus.collect_read(BusOwner::SystolicDma, addr) {
                    OpStatus::Complete(block) => Some(block),
                    OpStatus::Busy => None,
                }
            }
            _ => None,
        };

        let issue_accepted = match self.dma.issue_req() {
            Some(DmaIssue::Read { addr }) => {
                matches!(
                    bus.issue_read(BusOwner::SystolicDma, addr),
                    OpStatus::Complete(())
                )
            }
            _ => false,
        };

        let (out, next_dma) = self.dma.evaluate(&DmaInputs {
            start,
            issue_accepted,
            collect_data,
            collect_write_ack: false,
            flush: false,
        });
        self.dma.commit(next_dma);

        if let Some((block_idx, block)) = out.completed_read {
            let boundary = if is_a { INNER_DIM } else { ARRAY_SIZE };
            let elem_start = block_idx * 4;
            let row = elem_start / boundary;
            let col_base = elem_start % boundary;

            for (i, bytes) in block.as_chunks::<4>().0.iter().enumerate() {
                let val = u32::from_le_bytes(*bytes);
                if is_a {
                    self.scratchpad.write_a(row, col_base + i, val);
                } else {
                    self.scratchpad.write_b(col_base + i, row, val);
                }
            }
        }

        out.done
    }

    fn step_dma_store(&mut self, bus: &mut SystemBus) -> bool {
        let start = if self.dma.is_ready_for_start() {
            Some(DmaCommand::Write {
                base_addr: self.addr_c,
                block_count: C_BLOCKS,
                row_blocks: ROW_BLOCKS,
                stride_bytes: self.stride_c as usize,
            })
        } else {
            None
        };

        let collect_write_ack = match self.dma.collect_req() {
            Some(DmaCollect::Write { addr }) => {
                matches!(
                    bus.collect_write(BusOwner::SystolicDma, addr),
                    OpStatus::Complete(())
                )
            }
            _ => false,
        };

        let issue_accepted = match self.dma.issue_req() {
            Some(DmaIssue::Write { addr, block_idx }) => {
                let elem_start = block_idx * 4;
                let row = elem_start / ARRAY_SIZE;
                let col = elem_start % ARRAY_SIZE;

                let mut block = [0u8; 16];
                for i in 0..4 {
                    let val = self.pes[row][col + i].psum as u32;
                    block[i * 4..(i + 1) * 4].copy_from_slice(&val.to_le_bytes());
                }

                matches!(
                    bus.issue_write(BusOwner::SystolicDma, addr, &block),
                    OpStatus::Complete(())
                )
            }
            _ => false,
        };

        let (out, next_dma) = self.dma.evaluate(&DmaInputs {
            start,
            issue_accepted,
            collect_data: None,
            collect_write_ack,
            flush: false,
        });
        self.dma.commit(next_dma);

        out.done
    }

    pub fn active_pe_count(&self) -> u64 {
        if self.state != SystolicState::Computing {
            return 0;
        }
        self.pes.iter().flatten().filter(|pe| pe.is_active).count() as u64
    }
}

impl Default for SystolicArray {
    fn default() -> Self {
        Self::new()
    }
}
