pub mod execute;
pub mod instruction_decode;
pub mod instruction_fetch;
pub mod memory_access;
pub mod write_back;

use super::control::ControlSignals;

// pipline register structures
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IfIdRegister {
    pub pc: u32,
    pub instruction: u32,

    pub valid: bool, // 유효한 명령어인지 여부 (false = 파이프라인 버블)
}
impl Default for IfIdRegister {
    fn default() -> Self {
        Self {
            pc: 0,
            instruction: 0x00000013, // NOP 명령어로 초기화
            valid: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct IdExRegister {
    pub control: ControlSignals,

    pub pc: u32,

    pub rd: u8,
    pub rs1: u8,
    pub rs2: u8,

    pub rs1_data: u32,
    pub rs2_data: u32,

    pub imm: i32,

    pub valid: bool, // 유효한 명령어인지 여부 (false = 파이프라인 버블)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ExMemRegister {
    pub control: ControlSignals,

    pub pc: u32,

    pub branch_target: Option<u32>,
    pub alu_result: u32,

    pub rd: u8,
    pub rs2_data: u32,

    pub valid: bool, // 유효한 명령어인지 여부 (false = 파이프라인 버블)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MemWbRegister {
    pub control: ControlSignals,

    pub alu_result: u32,
    pub mem_data: u32,
    pub rd: u8,

    pub valid: bool, // 유효한 명령어인지 여부 (false = 파이프라인 버블)
}
