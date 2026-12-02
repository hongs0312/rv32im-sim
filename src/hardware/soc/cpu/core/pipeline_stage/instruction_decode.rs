use crate::hardware::soc::cpu::core::control::control_unit::ControlUnit;
use crate::hardware::soc::cpu::core::decoder::Decoder;
use crate::hardware::soc::cpu::core::register::RegisterFile;

use super::{IdExRegister, IfIdRegister};

pub fn execute(regs: &RegisterFile, if_id_reg: IfIdRegister) -> IdExRegister {
    if !if_id_reg.valid {
        return IdExRegister::default();
    }

    let (pc, instruction) = (if_id_reg.pc, if_id_reg.instruction);
    let (funct7, rs2, rs1, funct3, rd, opcode) = Decoder::decode(instruction);

    let rs1_data = regs.read(rs1);
    let rs2_data = regs.read(rs2);
    let imm = Decoder::imm_gen(instruction);
    let control = ControlUnit::decode(opcode, funct3, funct7);

    IdExRegister {
        control,
        pc,
        rd,
        rs1,
        rs2,
        rs1_data,
        rs2_data,
        imm,
        valid: true,
    }
}
