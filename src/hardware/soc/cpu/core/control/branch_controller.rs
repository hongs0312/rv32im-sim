#[derive(Debug, Clone, Copy)]
pub struct BranchInputs {
    pub pc: u32,
    pub imm: u32,
    pub alu_out: u32,
    pub zero: bool,
    pub funct3: u8,
    pub is_branch: bool,
    pub is_jump: bool,
    pub is_jalr: bool,
}

pub struct BranchController;

impl BranchController {
    pub fn get_branch_condition(alu_out: u32, zero: bool, funct3: u8) -> bool {
        let f0 = (funct3 & 0b001) != 0; // funct3의 비트 0: 조건 반전 여부
        let f2 = (funct3 & 0b100) != 0; // funct3의 비트 2: slt/sltu(1) vs zero(0) 선택

        let l = (alu_out & 1) == 1;
        let signal = if f2 { l } else { zero };

        signal ^ f0
    }

    pub fn resolve_target(inputs: &BranchInputs) -> Option<u32> {
        let taken = inputs.is_jump
            || (inputs.is_branch
                && Self::get_branch_condition(inputs.alu_out, inputs.zero, inputs.funct3));

        if !taken {
            return None;
        }

        let target = if inputs.is_jalr {
            inputs.alu_out & !1
        } else {
            inputs.pc.wrapping_add(inputs.imm)
        };
        Some(target)
    }
}
