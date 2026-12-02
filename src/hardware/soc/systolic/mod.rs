pub mod mmio;
pub mod processing_element;
pub mod scratchpad;
mod transfer;

use crate::hardware::clocked::Clocked;
use crate::hardware::dma::BlockDma;
use crate::hardware::soc::system_bus::SystemBus;

use processing_element::{MAC_LATENCY, PeInputs, ProcessingElement};
use scratchpad::Scratchpad;
use transfer::LoadTarget;

pub const ARRAY_SIZE: usize = 16;
pub const INNER_DIM: usize = 16;

pub const CTRL_START: u32 = 1 << 0;
pub const CTRL_ACCUMULATE: u32 = 1 << 1;
pub const CTRL_SKIP_STORE: u32 = 1 << 2;

pub const SYSTOLIC_BASE: u32 = 0x4000_0000;
pub const SYSTOLIC_SIZE: u32 = 0x1000; // 4KB

const COMPUTE_CYCLES: usize = (ARRAY_SIZE * 2 - 2) + (INNER_DIM - 1) + MAC_LATENCY;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct StreamValue {
    pub value: u32,
    pub valid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystolicState {
    Idle,
    LoadingA,
    LoadingB,
    Computing,
    Storing,
    Done,
}

impl SystolicState {
    #[inline]
    pub fn status_code(self) -> u32 {
        match self {
            Self::Idle => 0,
            Self::LoadingA | Self::LoadingB | Self::Computing | Self::Storing => 1,
            Self::Done => 2,
        }
    }
}

pub struct SystolicArray {
    // MMIO 설정 레지스터
    pub addr_a: u32,
    pub addr_b: u32,
    pub addr_c: u32,
    pub stride_a: u32,
    pub stride_b: u32,
    pub stride_c: u32,
    pub store_c: bool,

    // 제어 상태 및 카운터
    pub state: SystolicState,
    pub cycle: usize,
    pub global_time: u32,

    // 하위 하드웨어 부품
    pub dma: BlockDma,
    pub scratchpad: Scratchpad,
    pub pes: [[ProcessingElement; ARRAY_SIZE]; ARRAY_SIZE],
}

impl SystolicArray {
    pub fn new() -> Self {
        Self {
            addr_a: 0,
            addr_b: 0,
            addr_c: 0,
            stride_a: (INNER_DIM * 4) as u32,
            stride_b: (ARRAY_SIZE * 4) as u32,
            stride_c: (ARRAY_SIZE * 4) as u32,
            store_c: true,

            state: SystolicState::Idle,
            cycle: 0,
            global_time: 0,

            dma: BlockDma::new(),
            scratchpad: Scratchpad::new(),
            pes: [[ProcessingElement::new(); ARRAY_SIZE]; ARRAY_SIZE],
        }
    }

    #[inline]
    pub fn status(&self) -> u32 {
        self.state.status_code()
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

        self.scratchpad.clear();
        for pe in self.pes.iter_mut().flatten() {
            if accumulate {
                pe.reset_pipeline();
            } else {
                pe.clear();
            }
        }

        self.dma = BlockDma::new();
        self.state = SystolicState::LoadingA;
    }

    /// 1사이클 FSM 디스패처
    pub fn tick(&mut self, bus: &mut SystemBus) {
        self.global_time = self.global_time.wrapping_add(1);

        match self.state {
            SystolicState::Idle | SystolicState::Done => {}

            SystolicState::LoadingA => {
                if self.step_load(bus, LoadTarget::MatrixA) {
                    self.state = SystolicState::LoadingB;
                }
            }

            SystolicState::LoadingB => {
                if self.step_load(bus, LoadTarget::MatrixB) {
                    self.cycle = 0;
                    self.state = SystolicState::Computing;
                }
            }

            SystolicState::Computing => {
                if self.step_compute() {
                    self.state = if self.store_c {
                        SystolicState::Storing
                    } else {
                        SystolicState::Done
                    };
                }
            }

            SystolicState::Storing => {
                if self.step_store(bus) {
                    self.state = SystolicState::Done;
                }
            }
        }
    }

    /// PE 어레이 1사이클 전파 (2-Phase Evaluate -> Commit). 완료 시 true 반환.
    fn step_compute(&mut self) -> bool {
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

        for row in 0..ARRAY_SIZE {
            for col in 0..ARRAY_SIZE {
                self.pes[row][col].commit(next_pes[row][col]);
            }
        }

        self.cycle += 1;
        self.cycle >= COMPUTE_CYCLES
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
