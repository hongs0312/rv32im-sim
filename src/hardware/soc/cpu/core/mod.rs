/*
    CPU & Core 모듈
- Core는 독립적인 명령어 실행 단위(RISC-V Hart)로, 5단계 파이프라인과 전용 L1 캐시를 포함함
- 향후 멀티코어(Multi-Hart), 분기 예측기(Branch Predictor), OoO 확장을 고려한 모듈화 구조
*/

pub mod alu;
pub mod cache;
pub mod control;
pub mod csr;
pub mod decoder;
pub mod mmu;
pub mod register;
pub mod types;
pub mod tests;

pub mod pipeline_stage;

pub use types::{PrivilegeMode, Trap};

use crate::hardware::clocked::Clocked;
use crate::hardware::soc::cpu::core::alu::{Alu, AluState};
use crate::hardware::soc::cpu::core::cache::L1Cache;
use crate::hardware::soc::cpu::core::control::SystemOp;
use crate::hardware::soc::cpu::core::control::hazard_detection_unit::{
    HazardDetectionUnit, LatchAction, PipelineStalls, RedirectFlush,
};
use crate::hardware::soc::cpu::core::csr::CsrFile;
use crate::hardware::soc::cpu::core::register::RegisterFile;
use crate::hardware::soc::system_bus::SystemBus;
use crate::hardware::soc::types::OpStatus;

use pipeline_stage::{ExMemRegister, IdExRegister, IfIdRegister, MemWbRegister};
use pipeline_stage::{execute, instruction_decode, instruction_fetch, memory_access, write_back};

/// 스테이지 실행 중 포착된 동기 예외와 플러시 범위
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingTrap {
    trap: Trap,
    epc: u32,
    flush: RedirectFlush,
}

/// 파이프라인 제어 흐름 전환 사유 (우선순위 순)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RedirectEvent {
    Interrupt {
        cause: u32,
        epc: u32,
    },
    Trap {
        trap: Trap,
        epc: u32,
        flush: RedirectFlush,
    },
    Mret,
    Sret,
    Branch(u32),
}

impl RedirectEvent {
    fn flush_scope(&self) -> RedirectFlush {
        match self {
            Self::Trap { flush, .. } => *flush,
            Self::Interrupt { .. } => RedirectFlush::FromMem,
            Self::Mret | Self::Sret | Self::Branch(_) => RedirectFlush::FromEx,
        }
    }
}

/// EX 단계의 실행 결과와 분기 판정 묶음
struct ExStageOutput {
    next_reg: ExMemRegister,
    next_alu_state: AluState,
    is_busy: bool,
    branch_target: Option<u32>,
}

/// 단일 프로세서 코어 (RISC-V Hart)
pub struct Core {
    pub hart_id: usize,
    pub pc: u32,
    pub regs: RegisterFile,
    pub alu: Alu,
    pub privilege_mode: PrivilegeMode,
    pub csr: CsrFile,

    // 코어 전용(Private) L1 캐시
    pub i_cache: L1Cache,
    pub d_cache: L1Cache,

    // 파이프라인 래치
    pub if_id_reg: IfIdRegister,
    pub id_ex_reg: IdExRegister,
    pub ex_mem_reg: ExMemRegister,
    pub mem_wb_reg: MemWbRegister,

    pub retired_insts: u64,
}

pub type Cpu = Core;

impl Core {
    pub fn new() -> Self {
        Self::new_with_id(0)
    }

    pub fn new_with_id(hart_id: usize) -> Self {
        Self {
            hart_id,
            pc: 0,
            regs: RegisterFile::new(),
            alu: Alu::new(),
            csr: CsrFile::new(),
            privilege_mode: PrivilegeMode::Machine,

            i_cache: L1Cache::new(),
            d_cache: L1Cache::new(),

            if_id_reg: IfIdRegister::default(),
            id_ex_reg: IdExRegister::default(),
            ex_mem_reg: ExMemRegister::default(),
            mem_wb_reg: MemWbRegister::default(),

            retired_insts: 0,
        }
    }

    pub fn tick(&mut self, mem_bus: &mut SystemBus) {
        let mut pending_trap: Option<PendingTrap> = None;

        // 1. WB & MEM
        write_back::execute(&mut self.regs, &mut self.retired_insts, self.mem_wb_reg);
        let (mem_busy, mem_wb) = self.step_mem_stage(mem_bus, &mut pending_trap);

        // 2. 비동기 인터럽트 선점 (MEM이 비지가 아닐 때 EX/ID/IF 생략 후 즉시 트랩 진입)
        if !mem_busy {
            if let Some(cause) = self.csr.check_pending_interrupt(self.privilege_mode) {
                let epc = self.oldest_uncommitted_pc();
                self.apply_redirect(RedirectEvent::Interrupt { cause, epc }, mem_bus);
                self.alu.commit(AluState::default());
                self.if_id_reg = IfIdRegister::default();
                self.id_ex_reg = IdExRegister::default();
                self.ex_mem_reg = ExMemRegister::default();
                self.mem_wb_reg = mem_wb;
                return;
            }
        }

        // 3. EX, ID, IF
        let ex_out = self.step_ex_stage(&mem_wb, mem_busy, &mut pending_trap);
        let load_use_hazard = HazardDetectionUnit::check_load_use(&self.id_ex_reg, &self.if_id_reg);
        let id_ex = instruction_decode::execute(&self.regs, self.if_id_reg);
        let (if_busy, if_id) = self.step_if_stage(mem_bus, &mut pending_trap);

        // 4. 제어 흐름 및 스톨 판정
        let redirect = Self::resolve_redirect(pending_trap, &ex_out, mem_busy);
        let redirect_flush = redirect.map_or(RedirectFlush::None, |ev| ev.flush_scope());
        let stalls = PipelineStalls {
            if_busy,
            load_use_hazard,
            ex_busy: ex_out.is_busy,
            mem_busy,
        };
        let ctrl = HazardDetectionUnit::resolve(stalls, redirect_flush);

        // 5. 클럭 엣지 반영 (PC, ALU, 파이프라인 래치)
        if let Some(event) = redirect {
            self.apply_redirect(event, mem_bus);
            self.alu.commit(AluState::default());
        } else {
            self.alu.commit(ex_out.next_alu_state);
            if ctrl.advance_pc {
                self.pc = self.pc.wrapping_add(4);
            }
        }

        Self::update_latch(&mut self.if_id_reg, if_id, ctrl.if_id);
        Self::update_latch(&mut self.id_ex_reg, id_ex, ctrl.id_ex);
        Self::update_latch(&mut self.ex_mem_reg, ex_out.next_reg, ctrl.ex_mem);
        Self::update_latch(&mut self.mem_wb_reg, mem_wb, ctrl.mem_wb);
    }

    #[inline]
    fn update_latch<T: Default>(slot: &mut T, next: T, action: LatchAction) {
        match action {
            LatchAction::Advance => *slot = next,
            LatchAction::Stall => {}
            LatchAction::Flush => *slot = T::default(),
        }
    }

    // ========================================================================
    // 파이프라인 스테이지 실행 및 예외 포착
    // ========================================================================

    fn step_mem_stage(
        &mut self,
        mem_bus: &mut SystemBus,
        pending_trap: &mut Option<PendingTrap>,
    ) -> (bool, MemWbRegister) {
        match memory_access::execute(
            &mut self.d_cache,
            &self.csr,
            self.privilege_mode,
            mem_bus,
            self.ex_mem_reg,
        ) {
            Ok(OpStatus::Busy) => (true, MemWbRegister::default()),
            Ok(OpStatus::Complete(reg)) => (false, reg),
            Err(trap) => {
                *pending_trap = Some(PendingTrap {
                    trap,
                    epc: self.ex_mem_reg.pc,
                    flush: RedirectFlush::FromMem,
                });
                (false, MemWbRegister::default())
            }
        }
    }

    fn step_ex_stage(
        &mut self,
        next_mem_wb_reg: &MemWbRegister,
        is_mem_busy: bool,
        pending_trap: &mut Option<PendingTrap>,
    ) -> ExStageOutput {
        match execute::execute(
            &self.alu,
            &self.regs,
            &mut self.csr,
            self.privilege_mode,
            self.id_ex_reg,
            next_mem_wb_reg,
            &self.mem_wb_reg,
            is_mem_busy,
        ) {
            Ok((OpStatus::Complete(ex_reg), next_alu_state)) => ExStageOutput {
                branch_target: ex_reg.branch_target,
                next_reg: ex_reg,
                next_alu_state,
                is_busy: false,
            },
            Ok((OpStatus::Busy, next_alu_state)) => ExStageOutput {
                next_reg: ExMemRegister::default(),
                next_alu_state,
                is_busy: true,
                branch_target: None,
            },
            Err(trap) => {
                if pending_trap.is_none() {
                    *pending_trap = Some(PendingTrap {
                        trap,
                        epc: self.id_ex_reg.pc,
                        flush: RedirectFlush::FromEx,
                    });
                }
                ExStageOutput {
                    next_reg: ExMemRegister::default(),
                    next_alu_state: AluState::default(),
                    is_busy: false,
                    branch_target: None,
                }
            }
        }
    }

    fn step_if_stage(
        &mut self,
        mem_bus: &mut SystemBus,
        pending_trap: &mut Option<PendingTrap>,
    ) -> (bool, IfIdRegister) {
        match instruction_fetch::execute(
            &mut self.i_cache,
            &self.csr,
            self.privilege_mode,
            self.pc,
            mem_bus,
        ) {
            Ok(OpStatus::Complete(reg)) => (false, reg),
            Ok(OpStatus::Busy) => (true, IfIdRegister::default()),
            Err(trap) => {
                if pending_trap.is_none() {
                    *pending_trap = Some(PendingTrap {
                        trap,
                        epc: self.pc,
                        flush: RedirectFlush::FromEx,
                    });
                }
                (false, IfIdRegister::default())
            }
        }
    }

    // ========================================================================
    // 제어 흐름 판정(순수) 및 리다이렉트 적용(상태 변경)
    // ========================================================================

    fn resolve_redirect(
        pending_trap: Option<PendingTrap>,
        ex_out: &ExStageOutput,
        mem_busy: bool,
    ) -> Option<RedirectEvent> {
        // MEM 스톨 중에는 진행 중인 D-Cache/EX 명령어를 보존하기 위해 리다이렉트 보류
        if mem_busy {
            return None;
        }

        if let Some(pt) = pending_trap {
            // 멀티사이클 EX 연산 진행 중 발생한 IF 예외는 EX 완료 후 처리
            if pt.flush != RedirectFlush::FromMem && ex_out.is_busy {
                return None;
            }
            return Some(RedirectEvent::Trap {
                trap: pt.trap,
                epc: pt.epc,
                flush: pt.flush,
            });
        }

        if !ex_out.next_reg.valid || ex_out.is_busy {
            return None;
        }

        match ex_out.next_reg.control.system_op {
            SystemOp::Mret => Some(RedirectEvent::Mret),
            SystemOp::Sret => Some(RedirectEvent::Sret),
            _ => ex_out.branch_target.map(RedirectEvent::Branch),
        }
    }

    fn apply_redirect(&mut self, event: RedirectEvent, mem_bus: &mut SystemBus) {
        let target_pc = match event {
            RedirectEvent::Interrupt { cause, epc } => {
                let trap = Trap { cause, tval: 0 };
                let (pc, mode) = self.csr.enter_trap(trap, epc, self.privilege_mode);
                self.privilege_mode = mode;
                pc
            }
            RedirectEvent::Trap { trap, epc, .. } => {
                let (pc, mode) = self.csr.enter_trap(trap, epc, self.privilege_mode);
                self.privilege_mode = mode;
                pc
            }
            RedirectEvent::Mret => {
                let (pc, mode) = self.csr.execute_mret();
                self.privilege_mode = mode;
                pc
            }
            RedirectEvent::Sret => {
                let (pc, mode) = self.csr.execute_sret();
                self.privilege_mode = mode;
                pc
            }
            RedirectEvent::Branch(pc) => pc,
        };

        self.pc = target_pc;
        self.i_cache.reset();
        mem_bus.reset();
    }

    fn oldest_uncommitted_pc(&self) -> u32 {
        if self.id_ex_reg.valid {
            self.id_ex_reg.pc
        } else if self.if_id_reg.valid {
            self.if_id_reg.pc
        } else {
            self.pc
        }
    }
}

impl Default for Core {
    fn default() -> Self {
        Self::new()
    }
}
