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

pub mod pipeline_stage;

pub use types::{PrivilegeMode, Trap};

use crate::hardware::clocked::Clocked;
use crate::hardware::soc::cpu::core::alu::{Alu, AluState};
use crate::hardware::soc::cpu::core::cache::L1Cache;
use crate::hardware::soc::cpu::core::control::branch_controller::BranchController;
use crate::hardware::soc::cpu::core::csr::CsrFile;
use crate::hardware::soc::cpu::core::register::RegisterFile;
use crate::hardware::soc::cpu::core::control::hazard_detection_unit::{
    HazardDetectionUnit, LatchAction, PipelineStalls,
};
use crate::hardware::soc::system_bus::SystemBus;
use crate::hardware::soc::types::OpStatus;

use pipeline_stage::{ExMemRegister, IdExRegister, IfIdRegister, MemWbRegister};
use pipeline_stage::{execute, instruction_decode, instruction_fetch, memory_access, write_back};

/// 파이프라인 제어 흐름 전환 사유 (우선순위 순)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RedirectEvent {
    Interrupt { cause: u32, epc: u32 },
    Trap { trap: Trap, epc: u32 },
    Mret,
    Sret,
    Branch(u32),
}

/// EX 단계의 실행 결과와 분기 판정 묶음
struct ExStageOutput {
    next_reg: ExMemRegister,
    next_alu_state: AluState,
    is_busy: bool,
    pcsrc: bool,
    branch_target: u32,
}

struct NextPipelineState {
    if_id: IfIdRegister,
    id_ex: IdExRegister,
    ex_mem: ExMemRegister,
    mem_wb: MemWbRegister,
    alu_state: AluState,
    stalls: PipelineStalls,
    redirect: Option<RedirectEvent>,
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

    /// 1클럭 사이클 실행: [평가 -> 커밋] 2단계 흐름
    pub fn pipeline_step(&mut self, mem_bus: &mut SystemBus, inject_nop: bool) {
        let next = self.evaluate_cycle(mem_bus, inject_nop);
        self.commit_cycle(mem_bus, inject_nop, next);
    }

    /// [Phase 1] 모든 파이프라인 스테이지 평가 및 다음 상태 계산
    fn evaluate_cycle(&mut self, mem_bus: &mut SystemBus, inject_nop: bool) -> NextPipelineState {
        let mut pending_trap: Option<(Trap, u32)> = None;

        // 1. WB & MEM
        write_back::execute(&mut self.regs, &mut self.retired_insts, self.mem_wb_reg);
        let (mem_busy, mem_wb) = self.step_mem_stage(mem_bus, &mut pending_trap);

        // 2. 비동기 인터럽트 선점 (MEM이 비지가 아닐 때 EX/ID/IF 평가 생략 후 트랩 전환)
        if !mem_busy {
            if let Some(cause) = self.csr.check_pending_interrupt(self.privilege_mode) {
                return NextPipelineState {
                    if_id: IfIdRegister::default(),
                    id_ex: IdExRegister::default(),
                    ex_mem: ExMemRegister::default(),
                    mem_wb,
                    alu_state: AluState::default(),
                    stalls: PipelineStalls::default(),
                    redirect: Some(RedirectEvent::Interrupt {
                        cause,
                        epc: self.oldest_uncommitted_pc(),
                    }),
                };
            }
        }

        // 3. EX, ID, IF
        let ex_out = self.step_ex_stage(&mem_wb, mem_busy, &mut pending_trap);
        let load_use_hazard = HazardDetectionUnit::check_load_use(
            self.id_ex_reg.control.mem_read,
            self.id_ex_reg.rd,
            self.if_id_reg.instruction,
        );
        let id_ex = instruction_decode::execute(&self.regs, self.if_id_reg);
        let (if_busy, if_id) = self.step_if_stage(mem_bus, inject_nop, &mut pending_trap);

        // 4. 제어 흐름 및 스톨 취합
        let redirect = Self::resolve_redirect(pending_trap, &ex_out);
        let stalls = PipelineStalls {
            if_busy,
            load_use_hazard,
            ex_busy: ex_out.is_busy,
            mem_busy,
        };

        NextPipelineState {
            if_id,
            id_ex,
            ex_mem: ex_out.next_reg,
            mem_wb,
            alu_state: ex_out.next_alu_state,
            stalls,
            redirect,
        }
    }

    /// [Phase 2] 클럭 엣지 반영 (CSR, PC, 래치, ALU 상태 일괄 커밋)
    fn commit_cycle(&mut self, mem_bus: &mut SystemBus, inject_nop: bool, next: NextPipelineState) {
        let ctrl = HazardDetectionUnit::resolve(next.stalls, next.redirect.is_some(), inject_nop);

        if let Some(event) = next.redirect {
            self.apply_redirect(event, mem_bus);
            self.alu.commit(AluState::default());
        } else {
            self.alu.commit(next.alu_state);
            if ctrl.advance_pc {
                self.pc = self.pc.wrapping_add(4);
            }
        }

        Self::update_latch(&mut self.if_id_reg, next.if_id, ctrl.if_id);
        Self::update_latch(&mut self.id_ex_reg, next.id_ex, ctrl.id_ex);
        Self::update_latch(&mut self.ex_mem_reg, next.ex_mem, ctrl.ex_mem);
        Self::update_latch(&mut self.mem_wb_reg, next.mem_wb, ctrl.mem_wb);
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
        pending_trap: &mut Option<(Trap, u32)>,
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
                *pending_trap = Some((trap, self.ex_mem_reg.pc));
                (false, MemWbRegister::default())
            }
        }
    }

    fn step_ex_stage(
        &mut self,
        next_mem_wb_reg: &MemWbRegister,
        is_mem_busy: bool,
        pending_trap: &mut Option<(Trap, u32)>,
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
            Ok((OpStatus::Complete(ex_reg), next_alu_state)) => {
                let branch_taken = ex_reg.control.branch
                    && BranchController::get_branch_condition(
                        ex_reg.alu_result,
                        ex_reg.zero,
                        ex_reg.control.funct3,
                    );
                let pcsrc = ex_reg.control.jump || branch_taken;

                ExStageOutput {
                    next_reg: ex_reg,
                    next_alu_state,
                    is_busy: false,
                    pcsrc,
                    branch_target: ex_reg.target_pc,
                }
            }
            Ok((OpStatus::Busy, next_alu_state)) => ExStageOutput {
                next_reg: ExMemRegister::default(),
                next_alu_state,
                is_busy: true,
                pcsrc: false,
                branch_target: 0,
            },
            Err(trap) => {
                if pending_trap.is_none() {
                    *pending_trap = Some((trap, self.id_ex_reg.pc));
                }
                ExStageOutput {
                    next_reg: ExMemRegister::default(),
                    next_alu_state: AluState::default(),
                    is_busy: false,
                    pcsrc: false,
                    branch_target: 0,
                }
            }
        }
    }

    fn step_if_stage(
        &mut self,
        mem_bus: &mut SystemBus,
        inject_nop: bool,
        pending_trap: &mut Option<(Trap, u32)>,
    ) -> (bool, IfIdRegister) {
        match instruction_fetch::execute(
            &mut self.i_cache,
            &self.csr,
            self.privilege_mode,
            self.pc,
            mem_bus,
            inject_nop,
        ) {
            Ok(OpStatus::Complete(reg)) => (false, reg),
            Ok(OpStatus::Busy) => (true, IfIdRegister::default()),
            Err(trap) => {
                if pending_trap.is_none() {
                    *pending_trap = Some((trap, self.pc));
                }
                (false, IfIdRegister::default())
            }
        }
    }

    // ========================================================================
    // 제어 흐름 판정(순수) 및 리다이렉트 적용(상태 변경)
    // ========================================================================

    fn resolve_redirect(
        pending_trap: Option<(Trap, u32)>,
        ex_out: &ExStageOutput,
    ) -> Option<RedirectEvent> {
        if let Some((trap, epc)) = pending_trap {
            Some(RedirectEvent::Trap { trap, epc })
        } else if ex_out.next_reg.control.is_mret {
            Some(RedirectEvent::Mret)
        } else if ex_out.next_reg.control.is_sret {
            Some(RedirectEvent::Sret)
        } else if ex_out.pcsrc {
            Some(RedirectEvent::Branch(ex_out.branch_target))
        } else {
            None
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
            RedirectEvent::Trap { trap, epc } => {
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
        if self.id_ex_reg.pc != 0 {
            self.id_ex_reg.pc
        } else if self.if_id_reg.pc != 0 {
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
