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

pub mod forwarding_unit;
pub mod hazard_detection_unit;

pub mod pipeline_stage;

use crate::hardware::clocked::Clocked;
use crate::hardware::soc::cpu::core::alu::AluState;
use crate::hardware::soc::cpu::core::csr::CsrFile;
use crate::hardware::soc::system_bus::SystemBus;
use crate::hardware::soc::types::OpStatus; // commit 호출을 위해 추가

use {
    alu::Alu, cache::L1Cache, control::branch_controller::BranchController,
    hazard_detection_unit::HazardDetectionUnit, register::RegisterFile,
};

use pipeline_stage::{ExMemRegister, IdExRegister, IfIdRegister, MemWbRegister};
use pipeline_stage::{execute, instruction_decode, instruction_fetch, memory_access, write_back};

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum PrivilegeMode {
    User = 0b00,       // 일반 애플리케이션 모드 (U-Mode)
    Supervisor = 0b01, // OS 커널 모드 (S-Mode)
    Machine = 0b11,    // 최상위 하드웨어/펌웨어 모드 (M-Mode)
}

impl PrivilegeMode {
    pub fn from_bits(bits: u32) -> Self {
        match bits & 0b11 {
            0b00 => Self::User,
            0b01 => Self::Supervisor,
            _ => Self::Machine,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trap {
    pub cause: u32, // scause 또는 mcause에 들어갈 예외 번호
    pub tval: u32,  // stval 또는 mtval에 들어갈 문제의 가상 주소/명령어
}

/// EX 단계의 실행 결과와 분기 판정을 묶어서 전달하는 내부 구조체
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
    redirect_pc: Option<u32>,
}

/// 각 파이프라인 단계의 스톨(Stall) 및 비지(Busy) 신호 묶음
struct PipelineStalls {
    if_busy: bool,
    load_use_hazard: bool,
    ex_busy: bool,
    mem_busy: bool,
}

/// 단일 프로세서 코어 (RISC-V Hart)
/// - 파이프라인 레지스터, 전용 L1 캐시, 연산기, 해저드 제어기를 하나로 캡슐화
pub struct Core {
    pub hart_id: usize, // 멀티코어 확장을 위한 코어 식별자 (mhartid)
    pub pc: u32,
    pub regs: RegisterFile,
    pub alu: Alu,
    pub privilege_mode: PrivilegeMode,

    pub csr: CsrFile,

    // 코어 전용(Private) L1 캐시
    pub i_cache: L1Cache,
    pub d_cache: L1Cache,

    // 코어 전용 파이프라인 래치
    pub if_id_reg: IfIdRegister,
    pub id_ex_reg: IdExRegister,
    pub ex_mem_reg: ExMemRegister,
    pub mem_wb_reg: MemWbRegister,

    pub retired_insts: u64, // 통계수집용 퇴역 명령어 카운터
                            // TODO: 향후 확장 시 이곳에 BranchPredictor, ReorderBuffer(OoO) 등을 코어 단위로 장착
}

// 기존 코드(pipeline_stage, SoC 등)와의 하위 호환성을 위한 타입 별칭
// 추후 멀티코어 전환 시 `pub struct Cpu { pub cores: Vec<Core> }` 형태로 분리 가능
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
        if let Some(next) = self.evaluate_cycle(mem_bus, inject_nop) {
            self.commit_cycle(mem_bus, inject_nop, next);
        }
    }

    /// [Phase 1] 모든 파이프라인 스테이지 평가 및 다음 상태 계산
    fn evaluate_cycle(
        &mut self,
        mem_bus: &mut SystemBus,
        inject_nop: bool,
    ) -> Option<NextPipelineState> {
        let mut pending_trap: Option<(Trap, u32)> = None;

        // 1. WB & MEM
        self.write_back(self.mem_wb_reg);
        let (mem_busy, mem_wb) = self.step_mem_stage(mem_bus, &mut pending_trap);

        // 2. 비동기 인터럽트 선점 (발생 시 즉시 플러시 후 종료)
        if !mem_busy && self.check_and_handle_interrupt(mem_bus, mem_wb) {
            return None;
        }

        // 3. EX, ID, IF
        let ex_out = self.step_ex_stage(&mem_wb, mem_busy, &mut pending_trap);
        let load_use_hazard = self.check_load_use_hazard();
        let id_ex = self.instruction_decode(self.if_id_reg);
        let (if_busy, if_id) = self.step_if_stage(mem_bus, inject_nop, &mut pending_trap);

        // 4. 제어 흐름 및 스톨 취합
        let redirect_pc = self.resolve_pc_redirect(pending_trap, &ex_out);
        let stalls = PipelineStalls {
            if_busy,
            load_use_hazard,
            ex_busy: ex_out.is_busy,
            mem_busy,
        };

        Some(NextPipelineState {
            if_id,
            id_ex,
            ex_mem: ex_out.next_reg,
            mem_wb,
            alu_state: ex_out.next_alu_state,
            stalls,
            redirect_pc,
        })
    }

    /// [Phase 2] 클럭 엣지 반영 (래치, PC, ALU 상태 일괄 커밋)
    fn commit_cycle(&mut self, mem_bus: &mut SystemBus, inject_nop: bool, next: NextPipelineState) {
        let stall_mem = next.stalls.mem_busy;
        let stall_ex = stall_mem || next.stalls.ex_busy;
        let stall_id = stall_ex || next.stalls.load_use_hazard;
        let stall_if = stall_id || next.stalls.if_busy;

        if let Some(target_pc) = next.redirect_pc {
            self.redirect_and_flush(target_pc, mem_bus);
        } else {
            self.alu.commit(next.alu_state);

            if !stall_if && !inject_nop {
                self.pc = self.pc.wrapping_add(4);
            }
            if !stall_id {
                self.if_id_reg = if next.stalls.if_busy {
                    Default::default()
                } else {
                    next.if_id
                };
            }
            if !stall_ex {
                self.id_ex_reg = if next.stalls.load_use_hazard {
                    Default::default()
                } else {
                    next.id_ex
                };
            }
        }

        if !stall_mem {
            self.ex_mem_reg = if next.stalls.ex_busy {
                Default::default()
            } else {
                next.ex_mem
            };
        }

        self.mem_wb_reg = if next.stalls.mem_busy {
            Default::default()
        } else {
            next.mem_wb
        };
    }

    // ========================================================================
    // 파이프라인 스테이지 제어 및 판정 래퍼 메서드
    // ========================================================================

    /// MEM 단계 실행 및 예외 포착 래퍼
    fn step_mem_stage(
        &mut self,
        mem_bus: &mut SystemBus,
        pending_trap: &mut Option<(Trap, u32)>,
    ) -> (bool, MemWbRegister) {
        match self.memory_access(mem_bus, self.ex_mem_reg) {
            Ok(OpStatus::Busy) => (true, MemWbRegister::default()),
            Ok(OpStatus::Complete(reg)) => (false, reg),
            Err(trap) => {
                // 가장 오래된 명령어(MEM 단계)의 예외이므로 최우선 등록
                *pending_trap = Some((trap, self.ex_mem_reg.pc));
                (false, MemWbRegister::default())
            }
        }
    }

    /// EX 단계 실행, 분기 조건 평가 및 예외 포착 래퍼
    fn step_ex_stage(
        &mut self,
        next_mem_wb_reg: &MemWbRegister,
        is_mem_busy: bool,
        pending_trap: &mut Option<(Trap, u32)>,
    ) -> ExStageOutput {
        match self.execute(self.id_ex_reg, next_mem_wb_reg, is_mem_busy) {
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
                next_alu_state, // 연산 중인 다음 상태 유지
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
                    next_alu_state: AluState::default(), // 예외 발생 시 초기화
                    is_busy: false,
                    pcsrc: false,
                    branch_target: 0,
                }
            }
        }
    }

    /// IF 단계 실행 및 예외 포착 래퍼
    fn step_if_stage(
        &mut self,
        mem_bus: &mut SystemBus,
        inject_nop: bool,
        pending_trap: &mut Option<(Trap, u32)>,
    ) -> (bool, IfIdRegister) {
        match self.instruction_fetch(mem_bus, inject_nop) {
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
    // 트랩, 분기 리다이렉트 및 래치 업데이트 헬퍼
    // ========================================================================

    /// 하드웨어 비동기 인터럽트 확인 및 즉시 트랩 진입 처리
    fn check_and_handle_interrupt(
        &mut self,
        mem_bus: &mut SystemBus,
        next_mem_wb_reg: MemWbRegister,
    ) -> bool {
        if let Some(cause) = self.csr.check_pending_interrupt(self.privilege_mode) {
            let return_pc = self.oldest_uncommitted_pc();
            let trap = Trap { cause, tval: 0 };
            let (trap_target_pc, new_mode) =
                self.csr.enter_trap(trap, return_pc, self.privilege_mode);

            self.privilege_mode = new_mode;

            self.redirect_and_flush(trap_target_pc, mem_bus);
            self.ex_mem_reg = ExMemRegister::default();
            self.mem_wb_reg = next_mem_wb_reg;
            return true;
        }
        false
    }

    /// 동기 예외(Trap), 특권 복귀(mret/sret), 분기/점프(pcsrc)에 따른 다음 타겟 PC 결정
    fn resolve_pc_redirect(
        &mut self,
        pending_trap: Option<(Trap, u32)>,
        ex_out: &ExStageOutput,
    ) -> Option<u32> {
        if let Some((trap, epc)) = pending_trap {
            let (target_pc, new_mode) = self.csr.enter_trap(trap, epc, self.privilege_mode);
            self.privilege_mode = new_mode;
            Some(target_pc)
        } else if ex_out.next_reg.control.is_mret {
            let (target_pc, new_mode) = self.csr.execute_mret();
            self.privilege_mode = new_mode;
            Some(target_pc)
        } else if ex_out.next_reg.control.is_sret {
            let (target_pc, new_mode) = self.csr.execute_sret();
            self.privilege_mode = new_mode;
            Some(target_pc)
        } else if ex_out.pcsrc {
            Some(ex_out.branch_target)
        } else {
            None
        }
    }

    fn check_load_use_hazard(&self) -> bool {
        HazardDetectionUnit::check_load_use(
            self.id_ex_reg.control.mem_read,
            self.id_ex_reg.rd,
            self.if_id_reg.instruction,
        )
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

    fn redirect_and_flush(&mut self, target_pc: u32, mem_bus: &mut SystemBus) {
        self.pc = target_pc;
        self.if_id_reg = IfIdRegister::default();
        self.id_ex_reg = IdExRegister::default();
        self.alu.commit(AluState::default()); // 플러시 시 ALU 상태도 유휴 상태로 초기화
        self.i_cache.reset();
        mem_bus.reset();
    }

    // ========================================================================
    // 하위 파이프라인 스테이지 모듈 호출부
    // ========================================================================

    fn instruction_fetch(
        &mut self,
        mem_bus: &mut SystemBus,
        inject_nop: bool,
    ) -> Result<OpStatus<IfIdRegister>, Trap> {
        instruction_fetch::execute(self, mem_bus, inject_nop)
    }

    fn instruction_decode(&mut self, if_id_reg: IfIdRegister) -> IdExRegister {
        instruction_decode::execute(self, if_id_reg)
    }

    fn execute(
        &mut self,
        id_ex_reg: IdExRegister,
        next_mem_wb_reg: &MemWbRegister,
        is_mem_busy: bool,
    ) -> Result<(OpStatus<ExMemRegister>, AluState), Trap> {
        execute::execute(self, id_ex_reg, next_mem_wb_reg, is_mem_busy)
    }

    fn memory_access(
        &mut self,
        mem_bus: &mut SystemBus,
        ex_mem_reg: ExMemRegister,
    ) -> Result<OpStatus<MemWbRegister>, Trap> {
        memory_access::execute(self, mem_bus, ex_mem_reg)
    }

    fn write_back(&mut self, mem_wb_reg: MemWbRegister) {
        write_back::execute(self, mem_wb_reg)
    }
}

impl Default for Core {
    fn default() -> Self {
        Self::new()
    }
}
