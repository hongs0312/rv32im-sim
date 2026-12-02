pub mod branch_controller;
pub mod control_unit;
pub mod forwarding_unit;
pub mod hazard_detection_unit;

use crate::hardware::soc::cpu::core::alu::types::AluOperation;

#[rustfmt::skip]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SystemOp {
    #[default]
    None,
    Ecall, Mret, Sret,
    Fence, FenceI,
    Csr(u8), // 기존 csr_op (= funct3)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ControlSignals {
    pub opcode: u8,
    pub funct3: u8,
    pub funct7: u8,

    // Execution 제어
    pub alu_src_a: bool, // false: rs1, true: PC (AUIPC, JAL 등)
    pub alu_src_b: bool, // false: rs2, true: Immediate
    pub alu_op: Option<AluOperation>,

    // Branch & Jump 제어 (jal/jalr 통합)
    pub branch: bool,  // Conditional Branch (BEQ, BNE 등)
    pub jump: bool,    // Unconditional Jump (JAL, JALR 통합)
    pub is_jalr: bool, // JALR 특화 (Base가 PC가 아닌 rs1임을 구분)

    // Memory 제어
    pub mem_read: bool,
    pub mem_write: bool,

    // Write Back 제어
    pub reg_write: bool,
    pub wb_src: bool, // false: ALU Output, true: Memory

    // System 제어
    pub system_op: SystemOp,
}

impl ControlSignals {
    pub fn new(opcode: u8, funct3: u8, funct7: u8) -> Self {
        Self {
            opcode,
            funct3,
            funct7,
            ..Default::default()
        }
    }
}

impl Default for ControlSignals {
    fn default() -> Self {
        Self {
            opcode: 0x13,
            funct3: 0x0,
            funct7: 0x00,

            alu_src_a: false,
            alu_src_b: false,
            alu_op: None,

            branch: false,
            jump: false,
            is_jalr: false,

            mem_read: false,
            mem_write: false,

            reg_write: false,
            wb_src: false,

            system_op: SystemOp::None,
        }
    }
}
