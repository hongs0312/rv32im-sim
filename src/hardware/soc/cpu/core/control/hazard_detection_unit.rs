use crate::hardware::soc::cpu::core::decoder::Decoder;
use crate::hardware::soc::cpu::core::pipeline_stage::{IdExRegister, IfIdRegister};

/// 각 파이프라인 단계의 스톨(Stall) 및 비지(Busy) 신호 묶음
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PipelineStalls {
    pub if_busy: bool,
    pub load_use_hazard: bool,
    pub ex_busy: bool,
    pub mem_busy: bool,
}

/// 제어 흐름 전환 시 플러시할 파이프라인 범위
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectFlush {
    None,
    FromEx,  // IF/ID, ID/EX 플러시 (EX 명령어 자체는 EX/MEM으로 통과)
    FromMem, // IF/ID, ID/EX, EX/MEM 모두 플러시 (MEM 예외 시 젊은 EX 명령어 폐기)
}

/// 클럭 엣지에서 파이프라인 래치 1개가 수행할 동작
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatchAction {
    Advance, // 다음 스테이지 결과 반영
    Stall,   // 기존 값 유지
    Flush,   // 버블(Default) 주입
}

/// 이번 사이클의 전체 파이프라인 제어 결정표
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipelineControl {
    pub advance_pc: bool,
    pub if_id: LatchAction,
    pub id_ex: LatchAction,
    pub ex_mem: LatchAction,
    pub mem_wb: LatchAction,
}

pub struct HazardDetectionUnit;

impl HazardDetectionUnit {
    /// EX 단계 Load 명령어의 결과를 ID 단계 명령어가 참조하면 1사이클 스톨
    pub fn check_load_use(id_ex: &IdExRegister, if_id: &IfIdRegister) -> bool {
        if !id_ex.valid || !if_id.valid {
            return false;
        }
        if !id_ex.control.mem_read || id_ex.rd == 0 {
            return false;
        }

        let (_, rs2, rs1, _, _, _) = Decoder::decode(if_id.instruction);
        (rs1 == id_ex.rd) || (rs2 == id_ex.rd)
    }

    pub fn resolve(
        stalls: PipelineStalls,
        redirect: RedirectFlush,
    ) -> PipelineControl {
        let has_redirect = redirect != RedirectFlush::None;

        let stall_mem = stalls.mem_busy;
        let stall_ex = stall_mem || stalls.ex_busy;
        let stall_id = stall_ex || stalls.load_use_hazard;
        let stall_if = stall_id || stalls.if_busy;

        let advance_pc = !has_redirect && !stall_if;

        let if_id = if has_redirect {
            LatchAction::Flush
        } else if stall_id {
            LatchAction::Stall
        } else if stalls.if_busy {
            LatchAction::Flush
        } else {
            LatchAction::Advance
        };

        let id_ex = if has_redirect {
            LatchAction::Flush
        } else if stall_ex {
            LatchAction::Stall
        } else if stalls.load_use_hazard {
            LatchAction::Flush
        } else {
            LatchAction::Advance
        };

        let ex_mem = if redirect == RedirectFlush::FromMem {
            LatchAction::Flush
        } else if stall_mem {
            LatchAction::Stall
        } else if stalls.ex_busy {
            LatchAction::Flush
        } else {
            LatchAction::Advance
        };

        let mem_wb = if stalls.mem_busy {
            LatchAction::Flush
        } else {
            LatchAction::Advance
        };

        PipelineControl {
            advance_pc,
            if_id,
            id_ex,
            ex_mem,
            mem_wb,
        }
    }
}

#[cfg(test)]
mod tests;