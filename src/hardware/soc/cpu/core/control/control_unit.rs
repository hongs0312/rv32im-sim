use crate::hardware::soc::cpu::core::alu::types::AluOperation;
use crate::hardware::units::types::{DivOp, IntOp, MulOp, ShiftOp};

use super::{ControlSignals, SystemOp};

pub struct ControlUnit;

impl ControlUnit {
    pub fn decode(opcode: u8, funct3: u8, funct7: u8) -> ControlSignals {
        use AluOperation::{Div, Int, Mul, Shift};

        let mut control = ControlSignals::new(opcode, funct3, funct7);

        match opcode {
            0x37 => {
                // LUI
                control.alu_src_b = true;
                control.alu_op = Some(Int(IntOp::PassB));
                control.reg_write = true;
                control.wb_src = false;
            }
            0x17 => {
                // AUIPC (PC + Imm)
                control.alu_src_a = true;
                control.alu_src_b = true;
                control.alu_op = Some(Int(IntOp::Add));
                control.reg_write = true;
                control.wb_src = false;
            }
            0x33 => {
                // R-Type (RV32IM)
                control.alu_src_a = false;
                control.alu_src_b = false;
                control.alu_op = match (funct3, funct7) {
                    (0x0, 0x00) => Some(Int(IntOp::Add)),
                    (0x0, 0x20) => Some(Int(IntOp::Sub)),
                    (0x4, 0x00) => Some(Int(IntOp::Xor)),
                    (0x6, 0x00) => Some(Int(IntOp::Or)),
                    (0x7, 0x00) => Some(Int(IntOp::And)),
                    (0x1, 0x00) => Some(Shift(ShiftOp::Sll)),
                    (0x5, 0x00) => Some(Shift(ShiftOp::Srl)),
                    (0x5, 0x20) => Some(Shift(ShiftOp::Sra)),
                    (0x2, 0x00) => Some(Int(IntOp::Slt)),
                    (0x3, 0x00) => Some(Int(IntOp::Sltu)),

                    (0x0, 0x01) => Some(Mul(MulOp::Mul)),
                    (0x1, 0x01) => Some(Mul(MulOp::Mulh)),
                    (0x2, 0x01) => Some(Mul(MulOp::Mulhsu)),
                    (0x3, 0x01) => Some(Mul(MulOp::Mulhu)),
                    (0x4, 0x01) => Some(Div(DivOp::Div)),
                    (0x5, 0x01) => Some(Div(DivOp::Divu)),
                    (0x6, 0x01) => Some(Div(DivOp::Rem)),
                    (0x7, 0x01) => Some(Div(DivOp::Remu)),
                    _ => None,
                };
                control.reg_write = true;
                control.wb_src = false;
            }
            0x13 => {
                // I-Type ALU (NOP = addi x0, x0, 0 포함)
                control.alu_src_a = false;
                control.alu_src_b = true;
                control.alu_op = match funct3 {
                    0x0 => Some(Int(IntOp::Add)),
                    0x4 => Some(Int(IntOp::Xor)),
                    0x6 => Some(Int(IntOp::Or)),
                    0x7 => Some(Int(IntOp::And)),
                    0x2 => Some(Int(IntOp::Slt)),
                    0x3 => Some(Int(IntOp::Sltu)),
                    0x1 if funct7 == 0x00 => Some(Shift(ShiftOp::Sll)),
                    0x5 if funct7 == 0x00 => Some(Shift(ShiftOp::Srl)),
                    0x5 if funct7 == 0x20 => Some(Shift(ShiftOp::Sra)),
                    _ => None,
                };
                control.reg_write = true;
                control.wb_src = false;
            }
            0x03 => {
                // Load (Addr = rs1 + Imm)
                control.alu_src_a = false;
                control.alu_src_b = true;
                control.alu_op = Some(Int(IntOp::Add));
                control.mem_read = true;
                control.reg_write = true;
                control.wb_src = true;
            }
            0x23 => {
                // Store (Addr = rs1 + Imm)
                control.alu_src_a = false;
                control.alu_src_b = true;
                control.alu_op = Some(Int(IntOp::Add));
                control.mem_write = true;
            }
            0x63 => {
                // Branch Compare
                control.alu_src_a = false;
                control.alu_src_b = false;
                control.alu_op = match funct3 {
                    0x0 | 0x1 => Some(Int(IntOp::Sub)),
                    0x4 | 0x5 => Some(Int(IntOp::Slt)),
                    0x6 | 0x7 => Some(Int(IntOp::Sltu)),
                    _ => None,
                };
                control.branch = true;
            }
            0x6F => {
                // JAL (Target = PC + Imm)
                control.alu_src_a = true;
                control.alu_src_b = true;
                control.alu_op = Some(Int(IntOp::Add));
                control.jump = true;
                control.reg_write = true;
                control.wb_src = false;
            }
            0x67 => {
                // JALR (Target = (rs1 + Imm) & !1)
                control.alu_src_a = false;
                control.alu_src_b = true;
                control.alu_op = Some(Int(IntOp::Add));
                control.jump = true;
                control.is_jalr = true;
                control.reg_write = true;
                control.wb_src = false;
            }
            0x73 => {
                // SYSTEM (alu_op는 None 유지)
                if funct3 != 0b000 {
                    control.system_op = SystemOp::Csr(funct3); // bit 2(즉시값 여부) 보존
                    control.reg_write = true;
                    control.wb_src = false;
                } else {
                    control.system_op = match funct7 {
                        0x00 => SystemOp::Ecall,
                        0x08 => SystemOp::Sret,
                        0x09 => SystemOp::Fence, // SFENCE.VMA
                        0x18 => SystemOp::Mret,
                        _ => SystemOp::None,
                    };
                }
            }
            0x0F => {
                // FENCE / FENCE.I (alu_op는 None 유지)
                control.system_op = match funct3 {
                    0b001 => SystemOp::FenceI,
                    _ => SystemOp::Fence,
                };
            }
            _ => {}
        }

        control
    }
}
