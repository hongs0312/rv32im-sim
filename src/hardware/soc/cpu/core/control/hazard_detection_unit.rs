/*
    memory hazard 해결을 위한 hazard detection unit구현
    - hazard detection unit은 EX 단계에서 발생하는 memory hazard를 해결하기 위해 사용됨
    - EX 단계에서 load 명령어가 수행될 때, 다음 명령어가 load 명령어의 결과를 필요로 하는 경우, pipeline을 stall 시켜야 함
*/

use crate::hardware::soc::cpu::core::decoder::*;

/// 각 파이프라인 단계의 스톨(Stall) 및 비지(Busy) 신호 묶음
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PipelineStalls {
    pub if_busy: bool,
    pub load_use_hazard: bool,
    pub ex_busy: bool,
    pub mem_busy: bool,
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
    // load-use hazard detection
    // EX 단계에서 load 명령어가 수행될 때, 다음 명령어가 load 명령어의 결과를 필요로 하는 경우, pipeline을 stall 시켜야 함
    pub fn check_load_use(id_ex_mem_read: bool, id_ex_rd: u8, if_id_instruction: u32) -> bool {
        // EX 단계에서 load 명령어가 아니거나 쓰기 대상 레지스터가 x0이면 hazard 없음
        if !id_ex_mem_read || id_ex_rd == 0 {
            return false;
        }

        // IF 단계에서 명령어를 디코딩하여 rs1, rs2 레지스터를 확인
        let (_, rs2, rs1, _, _, _) = Decoder::decode(if_id_instruction);

        // load-use hazard 발생 여부를 판단
        (rs1 == id_ex_rd) || (rs2 == id_ex_rd)
    }

    pub fn resolve(
        stalls: PipelineStalls,
        has_redirect: bool,
        inject_nop: bool,
    ) -> PipelineControl {
        let stall_mem = stalls.mem_busy;
        let stall_ex = stall_mem || stalls.ex_busy;
        let stall_id = stall_ex || stalls.load_use_hazard;
        let stall_if = stall_id || stalls.if_busy;

        let advance_pc = !has_redirect && !stall_if && !inject_nop;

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

        let ex_mem = if stall_mem {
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
