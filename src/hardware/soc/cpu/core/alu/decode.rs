use super::AluOperation;
use crate::hardware::units::types::{DivOp, IntOp, MulOp, ShiftOp};

impl AluOperation {
    pub fn decode(alu_op: u8, funct3: u8, funct7: u8) -> Option<Self> {
        use AluOperation::{Div, Int, Mul, Shift};

        let op = match alu_op {
            0b000 => Int(IntOp::Add),

            0b001 => match funct3 {
                0x0 | 0x1 => Int(IntOp::Sub),
                0x4 | 0x5 => Int(IntOp::Slt),
                0x6 | 0x7 => Int(IntOp::Sltu),
                _ => return None,
            },

            0b010 => match (funct3, funct7) {
                (0x0, 0x00) => Int(IntOp::Add),
                (0x0, 0x20) => Int(IntOp::Sub),

                (0x4, 0x00) => Int(IntOp::Xor),
                (0x6, 0x00) => Int(IntOp::Or),
                (0x7, 0x00) => Int(IntOp::And),

                (0x1, 0x00) => Shift(ShiftOp::Sll),
                (0x5, 0x00) => Shift(ShiftOp::Srl),
                (0x5, 0x20) => Shift(ShiftOp::Sra),

                (0x2, 0x00) => Int(IntOp::Slt),
                (0x3, 0x00) => Int(IntOp::Sltu),

                (0x0, 0x01) => Mul(MulOp::Mul),
                (0x1, 0x01) => Mul(MulOp::Mulh),
                (0x2, 0x01) => Mul(MulOp::Mulhsu),
                (0x3, 0x01) => Mul(MulOp::Mulhu),

                (0x4, 0x01) => Div(DivOp::Div),
                (0x5, 0x01) => Div(DivOp::Divu),
                (0x6, 0x01) => Div(DivOp::Rem),
                (0x7, 0x01) => Div(DivOp::Remu),

                _ => return None,
            },

            0b011 => match funct3 {
                0x0 => Int(IntOp::Add),
                0x4 => Int(IntOp::Xor),
                0x6 => Int(IntOp::Or),
                0x7 => Int(IntOp::And),

                0x2 => Int(IntOp::Slt),
                0x3 => Int(IntOp::Sltu),

                0x1 if funct7 == 0x00 => Shift(ShiftOp::Sll),
                0x5 if funct7 == 0x00 => Shift(ShiftOp::Srl),
                0x5 if funct7 == 0x20 => Shift(ShiftOp::Sra),

                _ => return None,
            },

            0b100 => Int(IntOp::PassB),

            _ => return None,
        };

        Some(op)
    }
}
